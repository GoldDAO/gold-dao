use crate::state::read_state;
use candid::{Nat, Principal};
use icrc_ledger_types::icrc1::{
    account::{Account, Subaccount},
    transfer::TransferArg,
};
use sns_governance_canister::types::manage_neuron::Command;
use sns_governance_canister::types::ManageNeuron;
use sns_governance_canister::types::{
    get_neuron_response, manage_neuron::DisburseMaturity, manage_neuron_response, GetNeuron,
    Neuron, NeuronId,
};
use std::collections::BTreeSet;
use tracing::debug;
use tracing::{error, info, trace};
use types::SnsNeuronId;

pub async fn transfer_token(
    from_sub_account: Subaccount,
    to_account: Account,
    ledger_id: Principal,
    amount: Nat,
) -> Result<(), String> {
    match icrc_ledger_canister_c2c_client::icrc1_transfer(
        ledger_id,
        &(TransferArg {
            from_subaccount: Some(from_sub_account),
            to: to_account,
            fee: None,
            created_at_time: None,
            amount,
            memo: None,
        }),
    )
    .await
    {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(format!("Transfer error: {error:?}")),
        Err(error) => Err(format!("Network error: {error:?}")),
    }
}

/// Fetches `neuron_ids` from the SNS governance canister, one `get_neuron` call each.
///
/// Not `list_neurons(of_principal)`: that returns at most 100 neurons, ignores
/// `start_page_at`, and also lists neurons of other owners who added this canister as a
/// principal. A neuron SNS governance answers with an error for is left out (and logged);
/// a failed call fails the whole fetch, so the caller keeps the neurons it had.
pub async fn fetch_neurons(
    sns_governance_canister_id: Principal,
    neuron_ids: &BTreeSet<NeuronId>,
) -> Result<Vec<Neuron>, String> {
    let mut neurons = Vec::with_capacity(neuron_ids.len());
    for neuron_id in neuron_ids {
        debug!("Fetching neuron {neuron_id}");
        let response = sns_governance_canister_c2c_client::get_neuron(
            sns_governance_canister_id,
            &GetNeuron {
                neuron_id: Some(neuron_id.clone()),
            },
        )
        .await
        .map_err(|e| {
            let error_message = format!("Failed to fetch neuron {neuron_id}: {e:?}");
            error!("{error_message}");
            error_message
        })?;

        match response.result {
            Some(get_neuron_response::Result::Neuron(neuron)) => neurons.push(neuron),
            Some(get_neuron_response::Result::Error(e)) => error!(
                "SNS governance {sns_governance_canister_id} returned an error for managed neuron {neuron_id}: {}",
                e.error_message
            ),
            None => error!(
                "SNS governance {sns_governance_canister_id} returned nothing for managed neuron {neuron_id}"
            ),
        }
    }
    Ok(neurons)
}

pub enum RewardSumResult {
    Full(Nat),
    Partial(Nat, String),
    Empty,
}

impl RewardSumResult {
    pub fn get_internal(self) -> Nat {
        match self {
            RewardSumResult::Full(nat) => nat,
            RewardSumResult::Partial(nat, _) => nat,
            RewardSumResult::Empty => Nat::from(0u8),
        }
    }
}

pub enum ClaimRewardResult {
    Succesfull,
    Partial(String),
    Failed,
}

impl ClaimRewardResult {
    pub fn is_not_failed(&self) -> bool {
        !matches!(self, ClaimRewardResult::Failed)
    }
}

pub async fn distribute_rewards(sns_ledger_canister_id: Principal) -> Result<(), String> {
    let sns_rewards_canister_id = read_state(|state| state.data.sns_rewards_canister_id);

    let fee = icrc_ledger_canister_c2c_client::icrc1_fee(sns_ledger_canister_id)
        .await
        .map_err(|e| {
            let error_message = format!(
                "Failed to fetch the fee of ledger canister id {sns_ledger_canister_id}: {e:?}"
            );
            error!("{error_message}");
            error_message
        })?;
    // Transfer all the tokens to sns_rewards to be distributed
    match icrc_ledger_canister_c2c_client::icrc1_balance_of(
        sns_ledger_canister_id,
        &(Account {
            owner: ic_cdk::api::canister_self(),
            subaccount: None,
        }),
    )
    .await
    {
        Ok(balance) if balance <= fee => {
            info!("Nothing to transfer: the balance of {balance} does not cover the fee of {fee}");
            Ok(())
        }
        Ok(balance) => {
            match transfer_token(
                [0; 32],
                sns_rewards_canister_id.into(),
                sns_ledger_canister_id,
                balance - fee,
            )
            .await
            {
                Ok(_) => {
                    info!("Successfully transferred rewards");

                    Ok(())
                }
                Err(error_message) => {
                    let error_message = format!("Error during transfer rewards: {}", error_message);
                    error!(error_message);
                    Err(error_message)
                }
            }
        }
        Err(e) => {
            let error_message = format!(
                "Failed to fetch token balance of sns_neuron_controller from ledger canister id {} with ERROR : {:?}",
                sns_ledger_canister_id, e
            );
            error!("{}", error_message);
            Err(error_message)
        }
    }
}

// NOTE: those tokens transaction is a minting transfer, from the governance canister's
// main account (which is also the minting account) to the provided account.
pub async fn disburse_neuron_maturity(
    sns_governance_canister_id: Principal,
    neuron_ids: Vec<SnsNeuronId>,
    to_account: Option<sns_governance_canister::types::Account>,
) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();

    for neuron_id in neuron_ids {
        match sns_governance_canister_c2c_client::manage_neuron(
            sns_governance_canister_id,
            &ManageNeuron {
                subaccount: neuron_id.into(),
                command: Some(Command::DisburseMaturity(DisburseMaturity {
                    percentage_to_disburse: 100,
                    to_account: to_account.clone(),
                })),
            },
        )
        .await
        {
            Ok(manage_neuron_response) => match manage_neuron_response.command {
                Some(manage_neuron_response::Command::DisburseMaturity(response)) => {
                    trace!("Successfully disbursed maturity for neuron {:?}", response);
                }
                Some(response) => {
                    let error_msg =
                        format!("Unexpected response from manage_neuron: {:?}", response);
                    error!("{}", error_msg);
                    errors.push(error_msg);
                }
                None => {
                    let error_msg = "manage_neuron response contained no command.".to_string();
                    error!("{}", &error_msg);
                    errors.push(error_msg);
                }
            },
            Err(e) => {
                let error_msg = format!(
                    "Failed to disburse maturity for neuron {:?}: {:?}",
                    neuron_id, e
                );
                error!("{}", &error_msg);
                errors.push(error_msg);
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

// TODO: think on how to add delay here
use std::time::Duration;
pub async fn retry_with_attempts<F, Fut>(
    max_attempts: u8,
    _delay_duration: Duration,
    mut f: F,
) -> Result<(), String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    for attempt in 1..=max_attempts {
        match f().await {
            Ok(_) => {
                return Ok(());
            }
            Err(err) => {
                error!("Attempt {}: Error - {:?}", attempt, err);
                if attempt == max_attempts {
                    return Err(err);
                }
            }
        }
    }
    Ok(())
}
