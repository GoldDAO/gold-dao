use candid::Nat;
use candid::Principal;
use ic_cdk::call::Call;
use icrc_ledger_types::icrc1::account::Account;
use icrc_ledger_types::icrc1::account::Subaccount;
use icrc_ledger_types::icrc1::transfer::{TransferArg, TransferError};
use icrc_ledger_types::icrc2::allowance::{Allowance, AllowanceArgs};
use icrc_ledger_types::icrc2::approve::{ApproveArgs, ApproveError};
use std::time::Duration;
use tracing::error;

pub const MEMO_SWAP: [u8; 7] = [0x4f, 0x43, 0x5f, 0x53, 0x57, 0x41, 0x50]; // OC_SWAP

pub const RETRY_DELAY: Duration = Duration::from_secs(5 * 60); // each 5 minutes

pub async fn get_token_balance(
    ledger_id: Principal,
    subaccount: Option<Subaccount>,
) -> Result<Nat, String> {
    icrc_ledger_canister_c2c_client::icrc1_balance_of(
        ledger_id,
        &(Account {
            owner: ic_cdk::api::canister_self(),
            subaccount,
        }),
    )
    .await
    .map_err(|e| format!("Failed to fetch token balance: {:?}", e))
}

pub async fn get_token_balance_u128(
    ledger_id: Principal,
    subaccount: Option<Subaccount>,
) -> Result<u128, String> {
    let balance = get_token_balance(ledger_id, subaccount).await?;
    nat_to_u128(balance)
}

/// Balance of any account, e.g. the pool's subaccount for this canister.
pub async fn get_account_balance(ledger_id: Principal, account: Account) -> Result<u128, String> {
    let balance = icrc_ledger_canister_c2c_client::icrc1_balance_of(ledger_id, &account)
        .await
        .map_err(|e| format!("Failed to fetch token balance: {:?}", e))?;
    nat_to_u128(balance)
}

pub fn nat_to_u128(value: Nat) -> Result<u128, String> {
    u128::try_from(value.0.clone()).map_err(|_| format!("{value} does not fit u128"))
}

fn nat_to_u64(value: Nat) -> u64 {
    u64::try_from(value.0).unwrap_or(u64::MAX)
}

pub fn this_canister_account(subaccount: Option<Subaccount>) -> Account {
    Account {
        owner: ic_cdk::api::canister_self(),
        subaccount,
    }
}

/// Transfers `amount` (the fee comes on top) from an account of this canister.
/// Returns the block index.
pub async fn transfer_token(
    ledger_id: Principal,
    from_subaccount: Option<Subaccount>,
    to: Account,
    amount: u128,
    fee: u64,
) -> Result<u64, String> {
    let args = TransferArg {
        from_subaccount,
        to,
        fee: Some(fee.into()),
        created_at_time: Some(ic_cdk::api::time()),
        memo: Some(MEMO_SWAP.to_vec().into()),
        amount: amount.into(),
    };
    let response = Call::unbounded_wait(ledger_id, "icrc1_transfer")
        .with_arg(&args)
        .await
        .map_err(|e| format!("icrc1_transfer: {e}"))?;
    match response.candid::<Result<Nat, TransferError>>() {
        Ok(Ok(block)) => Ok(nat_to_u64(block)),
        Ok(Err(e)) => Err(format!("icrc1_transfer: {e}")),
        Err(e) => Err(format!("icrc1_transfer: {e}")),
    }
}

#[derive(Debug)]
pub enum ApproveFailure {
    /// expected_allowance did not match: the spender used the allowance, or it
    /// expired.
    AllowanceChanged(Nat),
    Failed(String),
}

impl std::fmt::Display for ApproveFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApproveFailure::AllowanceChanged(current) => {
                write!(f, "icrc2_approve: allowance changed to {current}")
            }
            ApproveFailure::Failed(e) => write!(f, "{e}"),
        }
    }
}

/// Sets the allowance of `spender` on the default account of this canister.
/// Returns the block index.
pub async fn approve_spender(
    ledger_id: Principal,
    spender: Account,
    amount: u128,
    expected_allowance: Option<u128>,
    expires_at: Option<u64>,
) -> Result<u64, ApproveFailure> {
    let args = ApproveArgs {
        from_subaccount: None,
        spender,
        amount: amount.into(),
        expected_allowance: expected_allowance.map(Nat::from),
        expires_at,
        fee: None,
        memo: Some(MEMO_SWAP.to_vec().into()),
        created_at_time: Some(ic_cdk::api::time()),
    };
    let response = Call::unbounded_wait(ledger_id, "icrc2_approve")
        .with_arg(&args)
        .await
        .map_err(|e| ApproveFailure::Failed(format!("icrc2_approve: {e}")))?;
    match response.candid::<Result<Nat, ApproveError>>() {
        Ok(Ok(block)) => Ok(nat_to_u64(block)),
        Ok(Err(ApproveError::AllowanceChanged { current_allowance })) => {
            Err(ApproveFailure::AllowanceChanged(current_allowance))
        }
        Ok(Err(e)) => Err(ApproveFailure::Failed(format!("icrc2_approve: {e}"))),
        Err(e) => Err(ApproveFailure::Failed(format!("icrc2_approve: {e}"))),
    }
}

/// Allowance of `spender` on the default account of this canister.
pub async fn get_allowance(ledger_id: Principal, spender: Account) -> Result<Allowance, String> {
    let args = AllowanceArgs {
        account: this_canister_account(None),
        spender,
    };
    Call::unbounded_wait(ledger_id, "icrc2_allowance")
        .with_arg(&args)
        .await
        .map_err(|e| format!("icrc2_allowance: {e}"))?
        .candid::<Allowance>()
        .map_err(|e| format!("icrc2_allowance: {e}"))
}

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

use ic_cdk_timers::TimerId;
use std::rc::Rc;
pub fn run_now_then_interval_with_args<F>(interval: Duration, func: F) -> TimerId
where
    F: Fn() + 'static,
{
    let func = Rc::new(func);

    ic_cdk_timers::set_timer(Duration::ZERO, {
        let func = Rc::clone(&func);
        move || func()
    });

    ic_cdk_timers::set_timer_interval(interval, {
        let func = Rc::clone(&func);
        move || func()
    })
}
