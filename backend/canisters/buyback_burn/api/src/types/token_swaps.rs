use candid::CandidType;
use ic_stable_structures::Storable;
use icrc_ledger_types::icrc1::account::Account;
use serde::{Deserialize, Serialize};
use types::TimestampMillis;

#[derive(Serialize, Deserialize, CandidType, Clone, Debug, PartialEq, Eq)]
pub struct TokenSwap {
    pub swap_id: u128,
    pub swap_client_id: u128,
    pub started: TimestampMillis,
    pub deposit_account: SwapSubtask<Account>,
    // Block index of the transfer straight into the pool's subaccount (swaps
    // made before the switch to approve and depositFrom).
    pub transfer: SwapSubtask<u64>,
    pub notified_dex_at: SwapSubtask,
    pub amount_swapped: SwapSubtask<Result<u128, String>>,
    pub withdrawn_from_dex_at: SwapSubtask<u128>,
    pub success: Option<bool>,
    pub is_archived: bool,
    // The fields below are missing (None) in records written before 1.4.0.
    //
    // Amount of the input token set aside for this swap in the default account.
    #[serde(default)]
    pub amount_in: Option<u128>,
    // Block index of the move from the job's source subaccount to the default
    // account, for jobs that do not sell from the default account.
    #[serde(default)]
    pub funding_transfer: SwapSubtask<u64>,
    // Block index of the ICRC-2 approval that lets the pool pull the deposit.
    #[serde(default)]
    pub approve: SwapSubtask<u64>,
    // Amount of an unused input put back into the job's source subaccount.
    #[serde(default)]
    pub returned_to_source: SwapSubtask<u128>,
    // When the recovery job got the funds of this swap back from the pool.
    #[serde(default)]
    pub recovered_at: SwapSubtask<TimestampMillis>,
}

use candid::{Decode, Encode};
use ic_stable_structures::storable::Bound;
use std::borrow::Cow;
pub const MAX_SWAP_INFO_BYTES_SIZE: u32 = 1000;
// Longest error text kept in a swap record. Errors come from other canisters
// and can be of any length.
pub const MAX_ERROR_LEN: usize = 200;
// Error length at which a record with every error set still fits
// MAX_SWAP_INFO_BYTES_SIZE. Longer errors are cut to it when a record that
// would not fit otherwise goes into the stable history.
pub const MAX_STORED_ERROR_LEN: usize = 72;

impl Storable for TokenSwap {
    fn to_bytes(&self) -> Cow<[u8]> {
        Cow::Owned(self.encode_within_bound())
    }
    fn from_bytes(bytes: Cow<[u8]>) -> Self {
        Decode!(&bytes, Self).expect("Failed to decode a stored token swap")
    }
    const BOUND: Bound = Bound::Bounded {
        max_size: MAX_SWAP_INFO_BYTES_SIZE,
        is_fixed_size: false,
    };
}

pub type SwapSubtask<T = ()> = Option<Result<T, String>>;

/// Where the funds of a swap are, as far as the record tells.
#[derive(Serialize, Deserialize, CandidType, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapFundsState {
    /// Nothing of this swap is left outside the accounts of the canister.
    Settled,
    /// The input went to the pool's subaccount for this canister and the pool
    /// never credited it. withdrawMistransferBalance gets it back.
    InPoolSubaccount,
    /// The pool credited the input (or the output of the swap) and it was not
    /// withdrawn yet.
    InPool,
    /// The input was moved to the default account for this swap and neither
    /// deposited nor returned to the job's source subaccount.
    InDefaultAccount,
    /// The pool was allowed to pull the deposit and it is not known whether it
    /// did. The allowance and the pool's balances tell.
    DepositUnknown,
}

impl TokenSwap {
    pub fn new(swap_id: u128, swap_client_id: u128, now: TimestampMillis) -> TokenSwap {
        TokenSwap {
            swap_id,
            swap_client_id,
            started: now,
            deposit_account: None,
            transfer: None,
            notified_dex_at: None,
            amount_swapped: None,
            withdrawn_from_dex_at: None,
            success: None,
            is_archived: false,
            amount_in: None,
            funding_transfer: None,
            approve: None,
            returned_to_source: None,
            recovered_at: None,
        }
    }

    pub fn funds_state(&self) -> SwapFundsState {
        if is_ok(&self.recovered_at) {
            return SwapFundsState::Settled;
        }
        let deposited = is_ok(&self.notified_dex_at);
        let withdrawn = is_ok(&self.withdrawn_from_dex_at);
        if is_ok(&self.transfer) {
            // Swaps that transferred the input straight into the pool's subaccount.
            return match (deposited, withdrawn) {
                (false, _) => SwapFundsState::InPoolSubaccount,
                (true, false) => SwapFundsState::InPool,
                (true, true) => SwapFundsState::Settled,
            };
        }
        if is_ok(&self.approve) && self.notified_dex_at.is_none() {
            return SwapFundsState::DepositUnknown;
        }
        if deposited && !withdrawn {
            return SwapFundsState::InPool;
        }
        // An input that came from a source subaccount has to go back there
        // unless it was swapped.
        let swapped = deposited && withdrawn && self.success == Some(true);
        if is_ok(&self.funding_transfer) && !swapped && !is_ok(&self.returned_to_source) {
            return SwapFundsState::InDefaultAccount;
        }
        SwapFundsState::Settled
    }

    /// Cuts every error text in the record to at most `max_len` bytes.
    pub fn shorten_errors(&mut self, max_len: usize) {
        shorten_subtask(&mut self.deposit_account, max_len);
        shorten_subtask(&mut self.transfer, max_len);
        shorten_subtask(&mut self.notified_dex_at, max_len);
        shorten_subtask(&mut self.withdrawn_from_dex_at, max_len);
        shorten_subtask(&mut self.funding_transfer, max_len);
        shorten_subtask(&mut self.approve, max_len);
        shorten_subtask(&mut self.returned_to_source, max_len);
        shorten_subtask(&mut self.recovered_at, max_len);
        match &mut self.amount_swapped {
            Some(Err(e)) | Some(Ok(Err(e))) => shorten_text(e, max_len),
            _ => {}
        }
    }

    /// Candid encoding of the record that always fits MAX_SWAP_INFO_BYTES_SIZE,
    /// so inserting it into the stable history can never trap. Error texts are
    /// cut further when the record would not fit otherwise.
    pub fn encode_within_bound(&self) -> Vec<u8> {
        let bytes = Encode!(self).expect("Failed to encode a token swap");
        if bytes.len() <= MAX_SWAP_INFO_BYTES_SIZE as usize {
            return bytes;
        }
        let mut shortened = self.clone();
        let mut max_len = MAX_STORED_ERROR_LEN;
        loop {
            shortened.shorten_errors(max_len);
            let bytes = Encode!(&shortened).expect("Failed to encode a token swap");
            if bytes.len() <= MAX_SWAP_INFO_BYTES_SIZE as usize || max_len == 0 {
                return bytes;
            }
            max_len /= 2;
        }
    }
}

fn is_ok<T>(subtask: &SwapSubtask<T>) -> bool {
    matches!(subtask, Some(Ok(_)))
}

fn shorten_subtask<T>(subtask: &mut SwapSubtask<T>, max_len: usize) {
    if let Some(Err(e)) = subtask {
        shorten_text(e, max_len);
    }
}

pub fn shorten_text(text: &mut String, max_len: usize) {
    const ELLIPSIS: &str = "...";
    if text.len() <= max_len {
        return;
    }
    let mut cut = max_len.saturating_sub(ELLIPSIS.len());
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
    if max_len >= ELLIPSIS.len() {
        text.push_str(ELLIPSIS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candid::Principal;

    fn worst_case_swap(error_len: usize) -> TokenSwap {
        let error = "\u{00e9}".repeat(error_len / 2 + 1);
        TokenSwap {
            swap_id: u128::MAX,
            swap_client_id: u128::MAX,
            started: u64::MAX,
            deposit_account: Some(Err(error.clone())),
            transfer: Some(Err(error.clone())),
            notified_dex_at: Some(Err(error.clone())),
            amount_swapped: Some(Ok(Err(error.clone()))),
            withdrawn_from_dex_at: Some(Err(error.clone())),
            success: Some(false),
            is_archived: true,
            amount_in: Some(u128::MAX),
            funding_transfer: Some(Err(error.clone())),
            approve: Some(Err(error.clone())),
            returned_to_source: Some(Err(error.clone())),
            recovered_at: Some(Err(error)),
        }
    }

    #[test]
    fn record_with_long_errors_fits_the_bound() {
        for error_len in [0, 50, MAX_ERROR_LEN, 1_000, 100_000] {
            let swap = worst_case_swap(error_len);
            let bytes = swap.to_bytes();
            assert!(
                bytes.len() <= MAX_SWAP_INFO_BYTES_SIZE as usize,
                "{} bytes for errors of {} bytes",
                bytes.len(),
                error_len
            );
            let decoded = TokenSwap::from_bytes(bytes);
            assert_eq!(decoded.swap_id, swap.swap_id);
            assert_eq!(decoded.amount_in, swap.amount_in);
        }
    }

    #[test]
    fn record_with_short_errors_is_stored_unchanged() {
        let mut swap = worst_case_swap(0);
        swap.shorten_errors(MAX_ERROR_LEN);
        let shortened = swap.clone();
        swap.shorten_errors(MAX_ERROR_LEN);
        assert_eq!(swap, shortened);
        assert_eq!(TokenSwap::from_bytes(swap.to_bytes()), swap);
    }

    #[test]
    fn largest_record_with_errors_at_the_stored_cap_fits_the_bound() {
        let mut swap = worst_case_swap(10_000);
        swap.shorten_errors(MAX_STORED_ERROR_LEN);
        assert!(Encode!(&swap).unwrap().len() <= MAX_SWAP_INFO_BYTES_SIZE as usize);
        // the deposit account is the largest value a subtask can hold
        swap.deposit_account = Some(Ok(Account {
            owner: Principal::from_slice(&[0xff; 29]),
            subaccount: Some([0xff; 32]),
        }));
        assert!(Encode!(&swap).unwrap().len() <= MAX_SWAP_INFO_BYTES_SIZE as usize);
    }

    #[test]
    fn record_with_a_few_errors_at_the_cap_is_not_cut() {
        let mut swap = TokenSwap::new(u128::MAX, u128::MAX, u64::MAX);
        let error = "x".repeat(MAX_ERROR_LEN);
        swap.transfer = Some(Ok(u64::MAX));
        swap.notified_dex_at = Some(Err(error.clone()));
        swap.amount_swapped = Some(Ok(Err(error.clone())));
        swap.withdrawn_from_dex_at = Some(Err(error));
        assert_eq!(TokenSwap::from_bytes(swap.to_bytes()), swap);
    }

    #[test]
    fn shorten_text_respects_char_boundaries() {
        let mut text = "\u{00e9}\u{00e9}\u{00e9}\u{00e9}".to_string(); // 8 bytes
        shorten_text(&mut text, 6);
        assert_eq!(text, "\u{00e9}...");
        let mut text = "abcdef".to_string();
        shorten_text(&mut text, 2);
        assert_eq!(text, "");
        let mut text = "abc".to_string();
        shorten_text(&mut text, 3);
        assert_eq!(text, "abc");
    }

    // Layout of the record before 1.4.0, as it sits in the stable history.
    #[derive(CandidType)]
    struct TokenSwapV1 {
        swap_id: u128,
        swap_client_id: u128,
        started: TimestampMillis,
        deposit_account: SwapSubtask<Account>,
        transfer: SwapSubtask<u64>,
        notified_dex_at: SwapSubtask,
        amount_swapped: SwapSubtask<Result<u128, String>>,
        withdrawn_from_dex_at: SwapSubtask<u128>,
        success: Option<bool>,
        is_archived: bool,
    }

    #[test]
    fn records_written_before_1_4_0_still_decode() {
        let old = TokenSwapV1 {
            swap_id: 7,
            swap_client_id: 3,
            started: 1_765_000_000_000,
            deposit_account: Some(Ok(Account {
                owner: Principal::anonymous(),
                subaccount: Some([1; 32]),
            })),
            transfer: Some(Ok(42)),
            notified_dex_at: Some(Err("assertion failed".to_string())),
            amount_swapped: None,
            withdrawn_from_dex_at: None,
            success: None,
            is_archived: false,
        };
        let swap = TokenSwap::from_bytes(Cow::Owned(Encode!(&old).unwrap()));
        assert_eq!(swap.swap_id, 7);
        assert_eq!(swap.transfer, Some(Ok(42)));
        assert_eq!(swap.amount_in, None);
        assert_eq!(swap.recovered_at, None);
        assert_eq!(swap.funds_state(), SwapFundsState::InPoolSubaccount);
    }

    fn swap() -> TokenSwap {
        TokenSwap::new(1, 1, 0)
    }

    #[test]
    fn swap_without_any_transfer_is_settled() {
        assert_eq!(swap().funds_state(), SwapFundsState::Settled);
        let mut s = swap();
        s.transfer = Some(Err("InsufficientFunds".to_string()));
        assert_eq!(s.funds_state(), SwapFundsState::Settled);
    }

    #[test]
    fn transfer_to_pool_subaccount_without_deposit_needs_recovery() {
        let mut s = swap();
        s.transfer = Some(Ok(1));
        s.notified_dex_at = Some(Err("assertion failed at SwapPool.mo:624".to_string()));
        assert_eq!(s.funds_state(), SwapFundsState::InPoolSubaccount);
        s.recovered_at = Some(Err("pool is in WithdrawOnly mode".to_string()));
        assert_eq!(s.funds_state(), SwapFundsState::InPoolSubaccount);
        s.recovered_at = Some(Ok(5));
        assert_eq!(s.funds_state(), SwapFundsState::Settled);
    }

    #[test]
    fn deposit_that_was_not_withdrawn_is_in_the_pool() {
        let mut s = swap();
        s.transfer = Some(Ok(1));
        s.notified_dex_at = Some(Ok(()));
        s.amount_swapped = Some(Ok(Err("slippage".to_string())));
        s.withdrawn_from_dex_at = Some(Err("timeout".to_string()));
        assert_eq!(s.funds_state(), SwapFundsState::InPool);
        s.withdrawn_from_dex_at = Some(Ok(1));
        assert_eq!(s.funds_state(), SwapFundsState::Settled);

        let mut s = swap();
        s.approve = Some(Ok(1));
        s.notified_dex_at = Some(Ok(()));
        assert_eq!(s.funds_state(), SwapFundsState::InPool);
    }

    #[test]
    fn approval_without_a_known_deposit_outcome_is_unknown() {
        let mut s = swap();
        s.funding_transfer = Some(Ok(1));
        s.approve = Some(Ok(2));
        assert_eq!(s.funds_state(), SwapFundsState::DepositUnknown);
        s.recovered_at = Some(Err("depositFrom timed out, revoke failed".to_string()));
        assert_eq!(s.funds_state(), SwapFundsState::DepositUnknown);
        s.notified_dex_at = Some(Err("not deposited".to_string()));
        assert_eq!(s.funds_state(), SwapFundsState::InDefaultAccount);
        s.returned_to_source = Some(Ok(99_970_000));
        assert_eq!(s.funds_state(), SwapFundsState::Settled);
    }

    #[test]
    fn funded_input_has_to_go_back_to_the_source() {
        let mut s = swap();
        s.funding_transfer = Some(Ok(1));
        s.approve = Some(Err("TemporarilyUnavailable".to_string()));
        assert_eq!(s.funds_state(), SwapFundsState::InDefaultAccount);
        s.returned_to_source = Some(Ok(2));
        assert_eq!(s.funds_state(), SwapFundsState::Settled);

        // the swap failed and the input was withdrawn to the default account
        let mut s = swap();
        s.funding_transfer = Some(Ok(1));
        s.approve = Some(Ok(2));
        s.notified_dex_at = Some(Ok(()));
        s.amount_swapped = Some(Ok(Err("slippage".to_string())));
        s.withdrawn_from_dex_at = Some(Ok(3));
        s.success = Some(false);
        assert_eq!(s.funds_state(), SwapFundsState::InDefaultAccount);

        // the swap went through
        s.amount_swapped = Some(Ok(Ok(100)));
        s.success = Some(true);
        assert_eq!(s.funds_state(), SwapFundsState::Settled);
    }
}
