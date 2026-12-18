use crate::memory::get_swap_history_memory;
use crate::memory::VM;
use crate::types::*;
use buyback_burn_api::get_active_swaps::Response;
use buyback_burn_api::token_swaps::{SwapFundsState, MAX_ERROR_LEN};
use candid::CandidType;
use ic_stable_structures::StableBTreeMap;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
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

    /// Ids of the active swaps of an exchange job whose funds are in `state`.
    pub fn ids_in_state(&self, swap_client_id: u128, state: SwapFundsState) -> Vec<u128> {
        let mut ids: Vec<u128> = self
            .swaps
            .values()
            .filter(|swap| swap.swap_client_id == swap_client_id && swap.funds_state() == state)
            .map(|swap| swap.swap_id)
            .collect();
        ids.sort();
        ids
    }

    /// True when an active swap of the exchange job has funds outside the
    /// canister's accounts or still to go back to the job's source subaccount.
    pub fn has_unsettled_swaps(&self, swap_client_id: u128) -> bool {
        self.swaps.values().any(|swap| {
            swap.swap_client_id == swap_client_id && swap.funds_state() != SwapFundsState::Settled
        })
    }

    pub fn get_metrics(&self) -> TokenSwapsMetrics {
        let mut active_swaps_by_funds_state = BTreeMap::new();
        for swap in self.swaps.values() {
            *active_swaps_by_funds_state
                .entry(format!("{:?}", swap.funds_state()))
                .or_insert(0) += 1;
        }
        TokenSwapsMetrics {
            active_swaps: self.swaps.clone(),
            active_swaps_len: self.swaps.len() as u64,
            active_swaps_by_funds_state,
            history_len: self.history.len(),
        }
    }
}

#[derive(CandidType, Serialize)]
pub struct TokenSwapsMetrics {
    active_swaps: HashMap<u128, TokenSwap>,
    active_swaps_len: u64,
    active_swaps_by_funds_state: BTreeMap<String, u64>,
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

    #[test]
    fn swaps_are_found_and_counted_by_funds_state() {
        let mut swaps = TokenSwaps::default();
        for client in [1, 1, 3] {
            let id = swaps.push_new(swap_config(client), 0).swap_id;
            swaps.update(id, |s| {
                s.transfer = Some(Ok(1));
                s.notified_dex_at = Some(Err("assertion failed".to_string()));
            });
        }
        let in_pool = swaps.push_new(swap_config(1), 0).swap_id;
        swaps.update(in_pool, |s| {
            s.approve = Some(Ok(1));
            s.notified_dex_at = Some(Ok(()));
        });
        swaps.push_new(swap_config(1), 0);

        assert_eq!(
            swaps.ids_in_state(1, SwapFundsState::InPoolSubaccount),
            vec![0, 1]
        );
        assert_eq!(
            swaps.ids_in_state(3, SwapFundsState::InPoolSubaccount),
            vec![2]
        );
        assert_eq!(swaps.ids_in_state(1, SwapFundsState::InPool), vec![in_pool]);
        assert!(swaps.has_unsettled_swaps(1));
        assert!(swaps.has_unsettled_swaps(3));
        assert!(!swaps.has_unsettled_swaps(2));
        let metrics = swaps.get_metrics();
        assert_eq!(metrics.active_swaps_by_funds_state["InPoolSubaccount"], 3);
        assert_eq!(metrics.active_swaps_by_funds_state["InPool"], 1);
        assert_eq!(metrics.active_swaps_by_funds_state["Settled"], 1);
    }
}
