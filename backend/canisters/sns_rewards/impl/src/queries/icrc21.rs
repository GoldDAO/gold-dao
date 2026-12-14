use crate::model::participation::confirmation_valid_until;
use crate::state::read_state;
use candid::Decode;
use ic_cdk::query;
use icrc_ledger_types::icrc21::errors::ErrorInfo;
use icrc_ledger_types::icrc21::errors::Icrc21Error;
use icrc_ledger_types::icrc21::lib::MAX_CONSENT_MESSAGE_ARG_SIZE_BYTES;
pub use sns_rewards_api_canister::icrc21::Args as Icrc21Args;
pub use sns_rewards_api_canister::icrc21::Response as Icrc21Response;
use strum_macros::Display;
use strum_macros::EnumIter;
use strum_macros::EnumString;
use time::OffsetDateTime;
use types::TimestampMillis;
use utils::env::Environment;
pub use utils::icrcs::icrc21;
use utils::icrcs::icrc21::create_consent_info;
use utils::icrcs::icrc21::create_error_response;

#[derive(PartialEq, Debug, EnumString, EnumIter, Display)]
#[strum(serialize_all = "snake_case")]
pub enum Icrc21Function {
    ClaimRewards,
    ClaimRewardsBatch,
    ConfirmParticipation,
}

#[query]
pub fn icrc21_canister_call_consent_message(args: Icrc21Args) -> Icrc21Response {
    if args.arg.len() > MAX_CONSENT_MESSAGE_ARG_SIZE_BYTES as usize {
        return Err(Icrc21Error::UnsupportedCanisterCall(ErrorInfo {
            description: format!(
                "The argument size is too large. The maximum allowed size is {} bytes.",
                MAX_CONSENT_MESSAGE_ARG_SIZE_BYTES
            ),
        }));
    }

    match args.method.parse::<Icrc21Function>() {
        Ok(Icrc21Function::ClaimRewards) => handle_claim_rewards_consent(args),
        Ok(Icrc21Function::ClaimRewardsBatch) => handle_claim_rewards_batch_consent(args),
        Ok(Icrc21Function::ConfirmParticipation) => {
            let valid_until = read_state(|state| {
                state
                    .data
                    .participation
                    .enforcement_start
                    .map(|start| confirmation_valid_until(state.env.now(), start))
            });
            confirm_participation_consent(args, valid_until)
        }
        Err(err) => create_error_response(format!("Unsupported method: {}", err)),
    }
}

fn handle_claim_rewards_consent(args: Icrc21Args) -> Icrc21Response {
    match Decode!(&args.arg, sns_rewards_api_canister::claim_reward::Args) {
        Ok(claim_args) => {
            let fields = vec![
                ("Action".to_string(), "Claim Rewards".to_string()),
                ("Method".to_string(), args.method.clone()),
                ("Neuron ID".to_string(), claim_args.neuron_id.to_string()),
                ("Token".to_string(), claim_args.token.clone()),
            ];

            let generic_message = format!(
                "You are about to claim rewards for neuron ID `{}` using token `{}`",
                claim_args.neuron_id, claim_args.token
            );

            create_consent_info(
                generic_message,
                "Claim Rewards".to_string(),
                fields,
                args.user_preferences.metadata,
            )
        }
        Err(_) => create_error_response("Failed to decode ClaimRewards arguments.".to_string()),
    }
}

fn handle_claim_rewards_batch_consent(args: Icrc21Args) -> Icrc21Response {
    match Decode!(
        &args.arg,
        sns_rewards_api_canister::claim_rewards_batch::Args
    ) {
        Ok(claim_args) => {
            let mut neuron_token_pairs = Vec::new();
            for arg in &claim_args.claim_reward_args {
                neuron_token_pairs.push(format!(
                    "Neuron ID: {}, Token: {}",
                    arg.neuron_id, arg.token
                ));
            }

            let fields = vec![
                ("Action".to_string(), "Claim Rewards Batch".to_string()),
                ("Method".to_string(), args.method.clone()),
                (
                    "Neurons & Tokens".to_string(),
                    neuron_token_pairs.join("; "),
                ),
            ];

            let generic_message = format!(
                "You are about to claim rewards for the following neurons and tokens: {}",
                neuron_token_pairs.join("; ")
            );

            create_consent_info(
                generic_message,
                "Claim Rewards Batch".to_string(),
                fields,
                args.user_preferences.metadata,
            )
        }
        Err(_) => {
            create_error_response("Failed to decode ClaimRewardsBatch arguments.".to_string())
        }
    }
}

fn confirm_participation_consent(
    args: Icrc21Args,
    valid_until: Option<TimestampMillis>,
) -> Icrc21Response {
    if Decode!(&args.arg).is_err() {
        return create_error_response(
            "Failed to decode ConfirmParticipation arguments.".to_string(),
        );
    }
    let Some(last_day) = valid_until.and_then(last_day_covered) else {
        return create_error_response("Confirmations are not open yet.".to_string());
    };

    let fields = vec![
        ("Action".to_string(), "Confirm participation".to_string()),
        ("Method".to_string(), args.method.clone()),
        (
            "Neurons".to_string(),
            "Every GOLDAO neuron on which this principal is the controller or a hotkey, as of \
             the last daily update at 09:00 UTC"
                .to_string(),
        ),
        (
            "Rewards kept through".to_string(),
            format!("{last_day} (UTC)"),
        ),
    ];
    let generic_message = format!(
        "You confirm that you take part in Gold DAO governance: you vote yourself, or you \
         chose the neuron you follow. This applies to every GOLDAO neuron on which this \
         principal is the controller or a hotkey, as of the last daily update at 09:00 UTC, \
         and keeps their rewards through {last_day} (UTC)"
    );

    create_consent_info(
        generic_message,
        "Confirm participation".to_string(),
        fields,
        args.user_preferences.metadata,
    )
}

/// Returns the last day, as YYYY-MM-DD in UTC, that a confirmation valid until
/// `valid_until` (exclusive) covers.
fn last_day_covered(valid_until: TimestampMillis) -> Option<String> {
    let last_second = i64::try_from(valid_until.checked_sub(1)? / 1000).ok()?;
    let date = OffsetDateTime::from_unix_timestamp(last_second)
        .ok()?
        .date();
    Some(date.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use candid::Encode;
    use icrc_ledger_types::icrc21::requests::{ConsentMessageMetadata, ConsentMessageSpec};
    use icrc_ledger_types::icrc21::responses::ConsentMessage;

    fn request(arg: Vec<u8>) -> Icrc21Args {
        Icrc21Args {
            arg,
            method: "confirm_participation".to_string(),
            user_preferences: ConsentMessageSpec {
                metadata: ConsentMessageMetadata {
                    language: "en".to_string(),
                    utc_offset_minutes: None,
                },
                device_spec: None,
            },
        }
    }

    // 2027-07-01 00:00 UTC
    const END_OF_Q2: TimestampMillis = 1_814_400_000_000;

    #[test]
    fn method_name_maps_to_confirm_participation() {
        assert_eq!(
            "confirm_participation".parse::<Icrc21Function>(),
            Ok(Icrc21Function::ConfirmParticipation)
        );
    }

    #[test]
    fn consent_names_the_last_day_covered() {
        let response = confirm_participation_consent(request(Encode!().unwrap()), Some(END_OF_Q2));

        let Ok(info) = response else {
            panic!("expected a consent message, got {response:?}");
        };
        let ConsentMessage::GenericDisplayMessage(text) = info.consent_message else {
            panic!("expected a generic display message");
        };
        assert!(
            text.contains("you vote yourself, or you chose the neuron you follow"),
            "{text}"
        );
        assert!(text.contains("through 2027-06-30 (UTC)"), "{text}");
        assert!(!text.contains(".."), "{text}");
    }

    #[test]
    fn consent_is_refused_while_confirmations_are_not_open() {
        assert!(confirm_participation_consent(request(Encode!().unwrap()), None).is_err());
    }

    #[test]
    fn consent_is_refused_for_arguments_that_are_not_candid() {
        let response =
            confirm_participation_consent(request(b"not candid".to_vec()), Some(END_OF_Q2));
        assert!(response.is_err());
    }
}
