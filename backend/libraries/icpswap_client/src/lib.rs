use anyhow::Result;
use candid::{CandidType, Nat};
use ic_cdk::call::{Call, CallErrorExt};
use ic_ledger_types::Subaccount;
use icpswap_swap_pool_canister::get_availability_state::AvailabilityState;
use icpswap_swap_pool_canister::get_mode::PoolMode;
use icpswap_swap_pool_canister::metadata::{PoolMetadata, Token};
use icpswap_swap_pool_canister::ICPSwapResult;
use icrc_ledger_types::icrc1::account::Account;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use types::CanisterId;
use types::TokenSymbol;

/// Calls to the pools wait at most this long. A pool is a third party canister
/// and could otherwise hold a call (and every job waiting for it) forever.
pub const POOL_CALL_TIMEOUT_SECONDS: u32 = 120;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PoolCallError {
    /// The pool did not run the call, nothing changed on its side.
    NotExecuted(String),
    /// The call may or may not have run (timeout, trap part way, unreadable
    /// reply). Read the balances before acting on it.
    Unknown(String),
    /// The pool ran the call and returned an error.
    Pool(String),
}

impl PoolCallError {
    /// True when the pool's state is known to be unchanged by the call.
    pub fn is_clean(&self) -> bool {
        !matches!(self, PoolCallError::Unknown(_))
    }
}

impl std::fmt::Display for PoolCallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PoolCallError::NotExecuted(e) => write!(f, "not executed: {e}"),
            PoolCallError::Unknown(e) => write!(f, "outcome unknown: {e}"),
            PoolCallError::Pool(e) => write!(f, "pool error: {e}"),
        }
    }
}

/// Balance of this canister in the pool, credited by deposits and swaps and
/// not withdrawn yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnusedBalance {
    pub input: u128,
    pub output: u128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenSide {
    Input,
    Output,
}

// NOTE: we use one ICPSwapClient to swap concrete token pair
#[derive(CandidType, Serialize, Deserialize, Clone, Debug)]
pub struct ICPSwapClient {
    client_id: u128,
    this_canister_id: CanisterId,
    swap_canister_id: CanisterId,
    token0: TokenSymbol,
    token1: TokenSymbol,
    zero_for_one: bool,
}

impl ICPSwapClient {
    pub fn new(
        client_id: u128,
        this_canister_id: CanisterId,
        swap_canister_id: CanisterId,
        token0: TokenSymbol,
        token1: TokenSymbol,
        zero_for_one: bool,
    ) -> Self {
        ICPSwapClient {
            client_id,
            this_canister_id,
            swap_canister_id,
            token0,
            token1,
            zero_for_one,
        }
    }

    pub fn deposit_account_internal(&self) -> Account {
        Account {
            owner: self.swap_canister_id,
            subaccount: Some(Subaccount::from(self.this_canister_id).0),
        }
    }

    pub async fn get_quote(
        &self,
        amount: u128,
        min_amount_out: u128,
    ) -> Result<Result<u128, String>> {
        let args = icpswap_swap_pool_canister::swap::Args {
            operator: self.this_canister_id,
            amount_in: amount.to_string(),
            zero_for_one: self.zero_for_one,
            amount_out_minimum: min_amount_out.to_string(),
        };
        match icpswap_swap_pool_canister_c2c_client::quote(self.swap_canister_id, &args).await? {
            ICPSwapResult::Ok(amount_out) => Ok(Ok(nat_to_u128(amount_out))),
            ICPSwapResult::Err(error) => Ok(Err(format!("{error:?}"))),
        }
    }

    // NOTE: ICPSwap API - https://dashboard.internetcomputer.org/canister/7eikv-2iaaa-aaaag-qdgwa-cai
    pub async fn deposit(&self, amount: u128) -> Result<u128> {
        let token = self.input_token();
        let args = icpswap_swap_pool_canister::deposit::Args {
            token: token.get_prod_token_info().ledger_id.to_string(),
            amount: amount.into(),
            fee: token.get_prod_token_info().fee.into(),
        };
        match icpswap_swap_pool_canister_c2c_client::deposit(self.swap_canister_id, &args).await? {
            ICPSwapResult::Ok(amount_deposited) => Ok(nat_to_u128(amount_deposited)),
            ICPSwapResult::Err(error) => Err(anyhow::anyhow!("{:?}", error)),
        }
    }

    pub async fn swap(&self, amount: u128, min_amount_out: u128) -> Result<Result<u128, String>> {
        let args = icpswap_swap_pool_canister::swap::Args {
            operator: self.this_canister_id,
            amount_in: amount.to_string(),
            zero_for_one: self.zero_for_one,
            amount_out_minimum: min_amount_out.to_string(),
        };
        match icpswap_swap_pool_canister_c2c_client::swap(self.swap_canister_id, &args).await? {
            ICPSwapResult::Ok(amount_out) => Ok(Ok(nat_to_u128(amount_out))),
            ICPSwapResult::Err(error) => Ok(Err(format!("{error:?}"))),
        }
    }

    pub async fn withdraw(&self, successful_swap: bool) -> Result<u128> {
        let token = if successful_swap {
            self.output_token()
        } else {
            self.input_token()
        };

        // Query the unused balance for our canister from the swap pool using C2C client
        let balance = match icpswap_swap_pool_canister_c2c_client::getUserUnusedBalance(
            self.swap_canister_id,
            &self.this_canister_id,
        )
        .await?
        {
            icpswap_swap_pool_canister::ICPSwapResult::Ok(unused_balance) => {
                if successful_swap {
                    if self.zero_for_one {
                        unused_balance.balance1
                    } else {
                        unused_balance.balance0
                    }
                } else {
                    if self.zero_for_one {
                        unused_balance.balance0
                    } else {
                        unused_balance.balance1
                    }
                }
            }
            icpswap_swap_pool_canister::ICPSwapResult::Err(error) => {
                return Err(anyhow::anyhow!(
                    "Failed to query unused balance from pool: {:?}",
                    error
                ));
            }
        };

        if balance == 0_u64 {
            // Nothing to withdraw
            return Ok(0);
        }

        let args = icpswap_swap_pool_canister::withdraw::Args {
            token: token.get_prod_token_info().ledger_id.to_string(),
            amount: balance,
            fee: token.get_prod_token_info().fee.into(),
        };
        match icpswap_swap_pool_canister_c2c_client::withdraw(self.swap_canister_id, &args).await? {
            ICPSwapResult::Ok(amount_out) => Ok(nat_to_u128(amount_out)),
            ICPSwapResult::Err(error) => Err(anyhow::anyhow!("{:?}", error)),
        }
    }

    async fn call_pool<A, R>(&self, method: &str, arg: A) -> Result<R, PoolCallError>
    where
        A: CandidType,
        R: CandidType + DeserializeOwned,
    {
        let response = Call::bounded_wait(self.swap_canister_id, method)
            .change_timeout(POOL_CALL_TIMEOUT_SECONDS)
            .with_arg(arg)
            .await
            .map_err(|e| {
                if e.is_clean_reject() {
                    PoolCallError::NotExecuted(format!("{method}: {e}"))
                } else {
                    PoolCallError::Unknown(format!("{method}: {e}"))
                }
            })?;
        response
            .candid::<R>()
            .map_err(|e| PoolCallError::Unknown(format!("{method}: {e}")))
    }

    pub async fn get_mode(&self) -> Result<PoolMode, PoolCallError> {
        self.call_pool("getMode", ()).await
    }

    pub async fn get_availability_state(&self) -> Result<AvailabilityState, PoolCallError> {
        self.call_pool("getAvailabilityState", ()).await
    }

    /// The pool's record (ledger and standard) of one of its tokens, as
    /// withdrawMistransferBalance wants it.
    pub async fn get_pool_token(&self, side: TokenSide) -> Result<Token, PoolCallError> {
        let response: ICPSwapResult<PoolMetadata> = self.call_pool("metadata", ()).await?;
        let metadata = pool_result(response)?;
        let ledger_id = self.token(side).get_prod_token_info().ledger_id.to_string();
        [metadata.token0, metadata.token1]
            .into_iter()
            .find(|token| token.address == ledger_id)
            .ok_or_else(|| PoolCallError::Pool(format!("{ledger_id} is not a token of the pool")))
    }

    pub async fn quote(&self, amount_in: u128) -> Result<u128, PoolCallError> {
        let response: ICPSwapResult<Nat> = self
            .call_pool("quote", self.swap_args(amount_in, 0))
            .await?;
        pool_result(response).and_then(nat_to_u128_checked)
    }

    pub async fn get_unused_balance(&self) -> Result<UnusedBalance, PoolCallError> {
        let response: icpswap_swap_pool_canister::getUserUnusedBalance::Response = self
            .call_pool("getUserUnusedBalance", self.this_canister_id)
            .await?;
        let balance = pool_result(response)?;
        Ok(unused_balance(
            self.zero_for_one,
            nat_to_u128_checked(balance.balance0)?,
            nat_to_u128_checked(balance.balance1)?,
        ))
    }

    /// Lets the pool pull `amount` of the input token from the default account
    /// of this canister. Needs an ICRC-2 allowance of amount + fee for the pool.
    pub async fn deposit_from(&self, amount: u128) -> Result<u128, PoolCallError> {
        let token = self.input_token().get_prod_token_info();
        let args = icpswap_swap_pool_canister::deposit_from::Args {
            token: token.ledger_id.to_string(),
            amount: amount.into(),
            fee: token.fee.into(),
        };
        let response: ICPSwapResult<Nat> = self.call_pool("depositFrom", args).await?;
        pool_result(response).and_then(nat_to_u128_checked)
    }

    /// Swaps `amount_in` of the input token credited in the pool.
    pub async fn swap_credited(
        &self,
        amount_in: u128,
        min_amount_out: u128,
    ) -> Result<u128, PoolCallError> {
        let response: ICPSwapResult<Nat> = self
            .call_pool("swap", self.swap_args(amount_in, min_amount_out))
            .await?;
        pool_result(response).and_then(nat_to_u128_checked)
    }

    /// Withdraws `amount` of a token credited in the pool, to the default
    /// account or to `subaccount` of this canister.
    pub async fn withdraw_credited(
        &self,
        side: TokenSide,
        amount: u128,
        subaccount: Option<[u8; 32]>,
    ) -> Result<u128, PoolCallError> {
        let token = self.token(side).get_prod_token_info();
        let response: ICPSwapResult<Nat> = match subaccount {
            Some(subaccount) if subaccount != [0; 32] => {
                let args = icpswap_swap_pool_canister::withdraw_to_subaccount::Args {
                    token: token.ledger_id.to_string(),
                    amount: amount.into(),
                    fee: token.fee.into(),
                    subaccount: subaccount.to_vec(),
                };
                self.call_pool("withdrawToSubaccount", args).await?
            }
            _ => {
                let args = icpswap_swap_pool_canister::withdraw::Args {
                    token: token.ledger_id.to_string(),
                    amount: amount.into(),
                    fee: token.fee.into(),
                };
                self.call_pool("withdraw", args).await?
            }
        };
        pool_result(response).and_then(nat_to_u128_checked)
    }

    /// Gets back what sits in the pool's subaccount for this canister (a
    /// transfer the pool never credited). The pool sends it to the default
    /// account of this canister.
    pub async fn withdraw_mistransfer_balance(&self, token: Token) -> Result<u128, PoolCallError> {
        let response: ICPSwapResult<Nat> =
            self.call_pool("withdrawMistransferBalance", token).await?;
        pool_result(response).and_then(nat_to_u128_checked)
    }

    fn swap_args(
        &self,
        amount_in: u128,
        min_amount_out: u128,
    ) -> icpswap_swap_pool_canister::swap::Args {
        icpswap_swap_pool_canister::swap::Args {
            operator: self.this_canister_id,
            amount_in: amount_in.to_string(),
            zero_for_one: self.zero_for_one,
            amount_out_minimum: min_amount_out.to_string(),
        }
    }

    pub fn token(&self, side: TokenSide) -> TokenSymbol {
        match side {
            TokenSide::Input => self.input_token(),
            TokenSide::Output => self.output_token(),
        }
    }

    pub fn client_id(&self) -> u128 {
        self.client_id
    }

    pub fn input_token(&self) -> TokenSymbol {
        if self.zero_for_one {
            self.token0
        } else {
            self.token1
        }
    }

    pub fn output_token(&self) -> TokenSymbol {
        if self.zero_for_one {
            self.token1
        } else {
            self.token0
        }
    }

    pub fn this_canister_id(&self) -> CanisterId {
        self.this_canister_id
    }

    pub fn swap_canister_id(&self) -> CanisterId {
        self.swap_canister_id
    }

    pub fn set_swap_canister_id(&mut self, swap_canister_id: CanisterId) {
        self.swap_canister_id = swap_canister_id;
    }

    pub fn zero_for_one(&self) -> bool {
        self.zero_for_one
    }
}

fn nat_to_u128(value: Nat) -> u128 {
    value.0.try_into().unwrap()
}

fn nat_to_u128_checked(value: Nat) -> Result<u128, PoolCallError> {
    u128::try_from(value.0.clone())
        .map_err(|_| PoolCallError::Pool(format!("amount {value} does not fit u128")))
}

fn pool_result<T>(result: ICPSwapResult<T>) -> Result<T, PoolCallError> {
    match result {
        ICPSwapResult::Ok(value) => Ok(value),
        ICPSwapResult::Err(error) => Err(PoolCallError::Pool(format!("{error:?}"))),
    }
}

fn unused_balance(zero_for_one: bool, balance0: u128, balance1: u128) -> UnusedBalance {
    if zero_for_one {
        UnusedBalance {
            input: balance0,
            output: balance1,
        }
    } else {
        UnusedBalance {
            input: balance1,
            output: balance0,
        }
    }
}

// fn convert_error(error: ICPSwapError) -> (RejectionCode, String) {
//     (RejectionCode::Unknown, format!("{error:?}"))
// }

#[cfg(test)]
mod tests {
    use super::*;
    use candid::Principal;
    use icpswap_swap_pool_canister::ICPSwapError;

    fn client(zero_for_one: bool) -> ICPSwapClient {
        let (token0, token1) = if zero_for_one {
            (TokenSymbol::ICP, TokenSymbol::GLDT)
        } else {
            (TokenSymbol::OGY, TokenSymbol::ICP)
        };
        ICPSwapClient::new(
            1,
            Principal::anonymous(),
            Principal::anonymous(),
            token0,
            token1,
            zero_for_one,
        )
    }

    #[test]
    fn unused_balance_follows_the_swap_direction() {
        assert_eq!(
            unused_balance(true, 5, 7),
            UnusedBalance {
                input: 5,
                output: 7
            }
        );
        assert_eq!(
            unused_balance(false, 5, 7),
            UnusedBalance {
                input: 7,
                output: 5
            }
        );
    }

    #[test]
    fn token_sides_follow_the_swap_direction() {
        assert_eq!(client(true).token(TokenSide::Input), TokenSymbol::ICP);
        assert_eq!(client(true).token(TokenSide::Output), TokenSymbol::GLDT);
        assert_eq!(client(false).token(TokenSide::Input), TokenSymbol::ICP);
        assert_eq!(client(false).token(TokenSide::Output), TokenSymbol::OGY);
    }

    #[test]
    fn pool_errors_are_clean_and_unknown_outcomes_are_not() {
        let error =
            pool_result::<Nat>(ICPSwapResult::Err(ICPSwapError::InsufficientFunds)).unwrap_err();
        assert_eq!(error, PoolCallError::Pool("InsufficientFunds".to_string()));
        assert!(error.is_clean());
        assert!(PoolCallError::NotExecuted(String::new()).is_clean());
        assert!(!PoolCallError::Unknown(String::new()).is_clean());
        assert!(nat_to_u128_checked(Nat::from(u128::MAX) + 1u8).is_err());
    }
}
