use crate::memory::get_swap_history_memory;
use crate::memory::VM;
use crate::types::*;
use buyback_burn_api::get_active_swaps::Response;
use buyback_burn_api::token_swaps::{SwapFundsState, MAX_ERROR_LEN};
use candid::CandidType;
use ic_stable_structures::StableBTreeMap;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tracing::error;
use types::TimestampMillis;

#[derive(Serialize, Deserialize)]
pub struct TokenSwaps {
    pub next_id: u128,
    pub swaps: HashMap<u128, TokenSwap>,
    #[serde(skip, default = "init_map")]
    pub history: StableBTreeMap<u128, TokenSwap, VM>,
}

fn init_map() -> StableBTreeMap<u128, TokenSwap, VM> {
    let memory = get_swap_history_memory();
    StableBTreeMap::init(memory)
}

impl Default for TokenSwaps {
    fn default() -> Self {
        Self {
            next_id: 0,
            swaps: HashMap::new(),
            history: init_map(),
        }
    }
}

impl TokenSwaps {
    pub fn push_new(&mut self, swap_config: SwapConfig, now: TimestampMillis) -> TokenSwap {
        let id = self.next_id;
        self.next_id += 1;

        let token_swap = TokenSwap::new(id, swap_config.swap_client_id, now);
        self.swaps.insert(id, token_swap.clone());

        token_swap
    }

    pub fn upsert(&mut self, mut swap: TokenSwap) {
        swap.shorten_errors(MAX_ERROR_LEN);
        self.swaps.insert(swap.swap_id, swap);
    }

    /// Changes only what `f` changes in the stored record, so a caller that
    /// awaited in between never writes back fields someone else has set.
    pub fn update<F: FnOnce(&mut TokenSwap)>(&mut self, swap_id: u128, f: F) -> Option<TokenSwap> {
        let swap = self.swaps.get_mut(&swap_id)?;
        f(swap);
        swap.shorten_errors(MAX_ERROR_LEN);
        Some(swap.clone())
    }

    pub fn get(&self, swap_id: u128) -> Option<&TokenSwap> {
        self.swaps.get(&swap_id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &TokenSwap> {
        self.swaps.values()
    }

    pub fn get_next_id(&self) -> u128 {
        self.next_id
    }

    pub fn get_swap_info(&self, swap_id: u128) -> Option<TokenSwap> {
        let swap_info_incomplete = self.swaps.get(&swap_id).cloned();
        let swap_info_completed = self.history.get(&swap_id);
        swap_info_incomplete.or(swap_info_completed)
    }

    pub fn archive_swap(&mut self, swap_id: u128) -> Result<(), String> {
        let swap_info = self.swaps.get(&swap_id);
        match swap_info {
            Some(swap) => {
                let mut modified_swap = swap.clone();
                modified_swap.is_archived = true;
                self.history.insert(swap_id, modified_swap.clone());
                self.swaps.remove(&swap_id);
                Ok(())
            }
            None => {
                error!("Failed to archive {swap_id}. Swap not found");
                Err(format!("Failed to archive {}. Swap not found", swap_id))
            }
        }
    }

    /// Moves the active swaps whose funds are all back in the canister's
    /// accounts to the history. Swaps with funds still in a pool or waiting to
    /// go back to their source subaccount stay active for the recovery job.
    pub fn archive_settled_swaps(&mut self) -> usize {
        let settled: Vec<u128> = self
            .swaps
            .values()
            .filter(|swap| swap.funds_state() == SwapFundsState::Settled)
            .map(|swap| swap.swap_id)
            .collect();
        for swap_id in &settled {
            let _ = self.archive_swap(*swap_id);
        }
        settled.len()
    }

    pub fn archive_if_settled(&mut self, swap_id: u128) -> bool {
        match self.swaps.get(&swap_id) {
            Some(swap) if swap.funds_state() == SwapFundsState::Settled => {
                self.archive_swap(swap_id).is_ok()
            }
            _ => false,
        }
    }

    pub fn get_active_swaps(&self) -> Response {
        self.swaps.clone()
    }

    pub fn get_metrics(&self) -> TokenSwapsMetrics {
        TokenSwapsMetrics {
            active_swaps: self.swaps.clone(),
            active_swaps_len: self.swaps.len() as u64,
            history_len: self.history.len(),
        }
    }
}

#[derive(CandidType, Serialize)]
pub struct TokenSwapsMetrics {
    active_swaps: HashMap<u128, TokenSwap>,
    active_swaps_len: u64,
    history_len: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use buyback_burn_api::icpswap::ICPSwapConfig;
    use buyback_burn_api::swap_config::ExchangeConfig;
    use candid::Principal;
    use types::TokenSymbol;

    fn swap_config(swap_client_id: u128) -> SwapConfig {
        SwapConfig {
            swap_client_id,
            input_token: TokenSymbol::ICP,
            output_token: TokenSymbol::GLDT,
            exchange_config: ExchangeConfig::ICPSwap(ICPSwapConfig::new(Principal::anonymous())),
        }
    }

    #[test]
    fn only_settled_swaps_are_archived() {
        let mut swaps = TokenSwaps::default();
        let stranded = swaps.push_new(swap_config(1), 0).swap_id;
        swaps.update(stranded, |s| {
            s.transfer = Some(Ok(10));
            s.notified_dex_at = Some(Err("assertion failed at SwapPool.mo:624".to_string()));
        });
        let orphan = swaps.push_new(swap_config(1), 0).swap_id;
        let done = swaps.push_new(swap_config(3), 0).swap_id;
        swaps.update(done, |s| {
            s.transfer = Some(Ok(11));
            s.notified_dex_at = Some(Ok(()));
            s.amount_swapped = Some(Ok(Ok(5)));
            s.withdrawn_from_dex_at = Some(Ok(1));
            s.success = Some(true);
        });

        assert_eq!(swaps.archive_settled_swaps(), 2);
        assert_eq!(
            swaps.swaps.keys().copied().collect::<Vec<_>>(),
            vec![stranded]
        );
        assert!(swaps.get_swap_info(orphan).unwrap().is_archived);
        assert!(swaps.get_swap_info(done).unwrap().is_archived);
        assert!(!swaps.archive_if_settled(stranded));

        swaps.update(stranded, |s| s.recovered_at = Some(Ok(2)));
        assert!(swaps.archive_if_settled(stranded));
        assert!(swaps.swaps.is_empty());
        assert_eq!(swaps.history.len(), 3);
    }

    #[test]
    fn update_changes_only_the_given_fields_and_caps_errors() {
        let mut swaps = TokenSwaps::default();
        let id = swaps.push_new(swap_config(1), 0).swap_id;
        swaps.update(id, |s| s.transfer = Some(Ok(10)));
        let updated = swaps
            .update(id, |s| s.notified_dex_at = Some(Err("e".repeat(10_000))))
            .unwrap();
        assert_eq!(updated.transfer, Some(Ok(10)));
        match updated.notified_dex_at {
            Some(Err(e)) => assert!(e.len() <= MAX_ERROR_LEN),
            other => panic!("unexpected {other:?}"),
        }
        assert!(swaps.update(id + 1, |s| s.success = Some(true)).is_none());
    }
}
