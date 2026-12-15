use super::swap_client::SwapClient;
use crate::types::*;
use icpswap_client::ICPSwapClient;
use types::CanisterId;

impl SwapClient for ICPSwapClient {
    fn get_swap_client_id(&self) -> u128 {
        self.client_id()
    }

    fn get_config(&self) -> SwapConfig {
        SwapConfig {
            swap_client_id: self.client_id(),
            input_token: self.input_token(),
            output_token: self.output_token(),
            exchange_config: ExchangeConfig::ICPSwap(ICPSwapConfig {
                swap_canister_id: self.swap_canister_id(),
                zero_for_one: self.zero_for_one(),
            }),
        }
    }

    fn set_swap_canister_id(&mut self, swap_canister_id: CanisterId) {
        self.set_swap_canister_id(swap_canister_id);
    }

    fn clone_box(&self) -> Box<dyn SwapClient> {
        Box::new(self.clone())
    }
}
