// Same arguments as deposit: the pool pulls `amount` from the caller's default
// account with an ICRC-2 transfer_from, so the caller approves amount + fee.
pub use crate::updates::deposit::*;
