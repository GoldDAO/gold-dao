use ic_stable_structures::{Memory, StableBTreeMap, Storable};
use serde::{Deserialize, Serialize};
use sns_governance_canister::types::NeuronId;
use sns_rewards_api_canister::payment_round::{PaymentRound, PaymentStatus};
use std::collections::BTreeMap;
use tracing::debug;
use types::TokenSymbol;

use crate::memory::{get_payment_round_history_memory, VM};

// ********************************
//    Payment Processor
// ********************************

// NOTE: Stable structures don't need to be serialized, hence the #[serde(skip)].
#[derive(Serialize, Deserialize)]
pub struct PaymentProcessor {
    /// Holds only PaymentRounds that are FULLY completed.
    #[serde(skip, default = "init_map")]
    pub round_history: StableBTreeMap<(TokenSymbol, u16), PaymentRound, VM>,
    /// Holds active PaymentRounds that are being processed
    pub active_rounds: BTreeMap<TokenSymbol, PaymentRound>,
}

fn init_map() -> StableBTreeMap<(TokenSymbol, u16), PaymentRound, VM> {
    let memory = get_payment_round_history_memory();
    StableBTreeMap::init(memory)
}

/// The id after the highest round id in `history`. Reads only the keys: the rounds
/// themselves are large and are never decoded here.
fn next_round_id<V: Storable, M: Memory>(
    history: &StableBTreeMap<(TokenSymbol, u16), V, M>,
) -> u16 {
    let max_key = history.keys().map(|(_symbol, id)| id).max().unwrap_or(0);

    if max_key == u16::MAX {
        1
    } else {
        max_key + 1
    }
}

impl Default for PaymentProcessor {
    fn default() -> Self {
        Self {
            round_history: init_map(),
            active_rounds: BTreeMap::new(),
        }
    }
}

impl PaymentProcessor {
    // gets the last key of the last completed payment round and circles from 1 - u16::MAX - each cycle is 125 years.
    pub fn next_key(&self) -> u16 {
        next_round_id(&self.round_history)
    }

    pub fn add_active_payment_round(&mut self, round: PaymentRound) {
        self.active_rounds.insert(round.token, round);
    }

    pub fn get_active_rounds(&self) -> Vec<PaymentRound> {
        self.active_rounds.values().cloned().collect()
    }

    pub fn set_active_payment_status(
        &mut self,
        round_token: &TokenSymbol,
        neuron_id: &NeuronId,
        new_status: PaymentStatus,
    ) {
        if let Some(round) = self.active_rounds.get_mut(round_token) {
            if let Some(payment) = round.payments.get_mut(neuron_id) {
                payment.1 = new_status;
            } else {
                debug!(
                    "ERROR - ROUND ID : {} & TOKEN :{:?} - set_active_payment_status failed - can't find neuron id {:?}",
                    round.id,
                    round_token,
                    neuron_id
                );
            }
        } else {
            debug!(
                "ERROR - set_active_payment_status failed - can't find round {:?} in active_rounds",
                round_token
            );
        }
    }

    /// The round `id` of `token`, if it is in the history. Decodes only that round.
    pub fn get_payment_round_history(
        &self,
        token: TokenSymbol,
        id: u16,
    ) -> Vec<(u16, PaymentRound)> {
        self.round_history
            .get(&(token, id))
            .map(|payment_round| (id, payment_round))
            .into_iter()
            .collect()
    }

    /// The first `limit` rounds of the history, in key order.
    pub fn get_all_round_history(&self, limit: usize) -> Vec<(u16, PaymentRound)> {
        self.round_history
            .iter()
            .take(limit)
            .map(|((_, round_id), payment_round)| (round_id, payment_round))
            .collect()
    }

    pub fn add_to_history(&mut self, payment_round: PaymentRound) {
        self.round_history
            .insert((payment_round.token, payment_round.id), payment_round);
    }

    pub fn delete_active_round(&mut self, round_token: TokenSymbol) {
        self.active_rounds.remove_entry(&round_token);
    }

    pub fn set_payment_round_retry_count(&mut self, token: &TokenSymbol, attempt: u8) {
        if let Some(round) = self.active_rounds.get_mut(token) {
            round.retries = attempt;
        } else {
            debug!(
                "ERROR - set_payment_round_retry_count - can't find active round for token {:?}",
                token
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::collections::BTreeMap;

    use candid::{Nat, Principal};
    use ic_stable_structures::{storable::Bound, DefaultMemoryImpl, StableBTreeMap, Storable};
    use sns_rewards_api_canister::payment_round::PaymentRound;
    use types::TokenSymbol;

    use crate::state::{init_state, mutate_state, read_state, RuntimeState};

    fn init_runtime_state() {
        init_state(RuntimeState::default());
    }

    #[test]
    fn test_key_incrementation() {
        init_runtime_state();

        let icp_token = TokenSymbol::ICP;
        let ogy_token = TokenSymbol::OGY;

        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 1,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: icp_token.clone(),
                date_initialized: 1,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });
        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 1,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: ogy_token.clone(),
                date_initialized: 1,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });

        read_state(|s| {
            assert_eq!(s.data.payment_processor.next_key(), 2);
        });

        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 2,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: icp_token.clone(),
                date_initialized: 200,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });

        read_state(|s| {
            assert_eq!(s.data.payment_processor.next_key(), 3);
        });

        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 3,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: icp_token.clone(),
                date_initialized: 1,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });
        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 3,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: ogy_token.clone(),
                date_initialized: 1,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });

        read_state(|s| {
            assert_eq!(s.data.payment_processor.next_key(), 4);
        });

        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 4,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: ogy_token.clone(),
                date_initialized: 1,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });

        read_state(|s| {
            assert_eq!(s.data.payment_processor.next_key(), 5);
        });
    }

    /// A value that fails the test as soon as it is decoded.
    struct Undecodable;

    impl Storable for Undecodable {
        fn to_bytes(&self) -> Cow<[u8]> {
            Cow::Borrowed(&[1, 2, 3])
        }
        fn from_bytes(_bytes: Cow<[u8]>) -> Self {
            panic!("next_round_id decoded a payment round")
        }
        const BOUND: Bound = Bound::Unbounded;
    }

    fn history_round(token: TokenSymbol, id: u16) -> PaymentRound {
        PaymentRound {
            id,
            round_funds_total: Nat::from(100u64),
            tokens_to_distribute: Nat::from(100u64),
            fees: Nat::from(100u64),
            ledger_id: Principal::anonymous(),
            token,
            date_initialized: 1,
            total_neuron_maturity: 100,
            payments: BTreeMap::default(),
            retries: 0,
        }
    }

    #[test]
    fn a_history_round_is_found_by_token_and_id() {
        init_runtime_state();
        mutate_state(|s| {
            for id in 1..=5 {
                for token in [TokenSymbol::ICP, TokenSymbol::OGY] {
                    s.data
                        .payment_processor
                        .add_to_history(history_round(token, id));
                }
            }
        });

        read_state(|s| {
            let found = s
                .data
                .payment_processor
                .get_payment_round_history(TokenSymbol::OGY, 3);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].0, 3);
            assert_eq!(found[0].1.token, TokenSymbol::OGY);

            assert!(s
                .data
                .payment_processor
                .get_payment_round_history(TokenSymbol::OGY, 6)
                .is_empty());
            assert!(s
                .data
                .payment_processor
                .get_payment_round_history(TokenSymbol::GOLDAO, 3)
                .is_empty());
        });
    }

    #[test]
    fn the_round_history_returns_at_most_the_limit() {
        init_runtime_state();
        mutate_state(|s| {
            for id in 1..=5 {
                s.data
                    .payment_processor
                    .add_to_history(history_round(TokenSymbol::ICP, id));
            }
        });

        read_state(|s| {
            let first = s.data.payment_processor.get_all_round_history(3);
            assert_eq!(
                first.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
                vec![1, 2, 3]
            );
            assert_eq!(s.data.payment_processor.get_all_round_history(10).len(), 5);
        });
    }

    #[test]
    fn next_round_id_reads_only_the_keys() {
        let mut history = StableBTreeMap::init(DefaultMemoryImpl::default());
        assert_eq!(super::next_round_id(&history), 1);

        for (token, id) in [
            (TokenSymbol::ICP, 3),
            (TokenSymbol::OGY, 7),
            (TokenSymbol::GOLDAO, 5),
        ] {
            history.insert((token, id), Undecodable);
        }
        assert_eq!(super::next_round_id(&history), 8);

        history.insert((TokenSymbol::WTN, u16::MAX), Undecodable);
        assert_eq!(super::next_round_id(&history), 1);
    }

    #[test]
    fn test_key_incrementation_with_skipped_rounds() {
        init_runtime_state();

        let icp_token = TokenSymbol::ICP;
        let ogy_token = TokenSymbol::OGY;
        let goldao_token = TokenSymbol::GOLDAO;

        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 1,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: icp_token.clone(),
                date_initialized: 1,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });

        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 2,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: icp_token.clone(),
                date_initialized: 1,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });

        read_state(|s| {
            assert_eq!(s.data.payment_processor.next_key(), 3);
        });

        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 3,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: icp_token.clone(),
                date_initialized: 200,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });

        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 3,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: ogy_token.clone(),
                date_initialized: 200,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });

        read_state(|s| {
            assert_eq!(s.data.payment_processor.next_key(), 4);
        });

        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 4,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: icp_token.clone(),
                date_initialized: 1,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });
        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 4,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: ogy_token.clone(),
                date_initialized: 1,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });
        mutate_state(|s| {
            s.data.payment_processor.add_to_history(PaymentRound {
                id: 4,
                round_funds_total: Nat::from(100u64),
                tokens_to_distribute: Nat::from(100u64),
                fees: Nat::from(100u64),
                ledger_id: Principal::anonymous(),
                token: goldao_token.clone(),
                date_initialized: 1,
                total_neuron_maturity: 100,
                payments: BTreeMap::default(),
                retries: 0,
            })
        });

        read_state(|s| {
            assert_eq!(s.data.payment_processor.next_key(), 5);
        });
    }
}
