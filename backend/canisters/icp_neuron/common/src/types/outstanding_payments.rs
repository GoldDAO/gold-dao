use candid::CandidType;
use icrc_ledger_types::icrc1::account::Account;
use serde::{Deserialize, Serialize};
use serde_with::serde_as;
use std::collections::HashMap;
use types::{NnsNeuronId, TimestampMillis};

/// How long a sent disburse may take to show in the stake of its neuron. The signed message
/// expires five minutes after it is prepared, so the IC can't take it in after that, and the NNS
/// executes a disburse within seconds of taking it in. A payment whose disburse was sent longer
/// ago than this and which the stake doesn't show was not made, and is sent again.
pub const SENT_PAYMENT_EXPIRY_MS: TimestampMillis = 60 * 60 * 1000;

#[derive(Default, Deserialize, Serialize, CandidType, Clone, PartialEq, Eq, Debug)]
pub struct OutstandingPaymentsList(HashMap<NnsNeuronId, PaymentsList>);

impl OutstandingPaymentsList {
    pub fn get_outstanding_payments(&self, neuron_id: NnsNeuronId) -> Option<PaymentsList> {
        self.0.get(&neuron_id).cloned()
    }

    pub fn remove_from_list(&mut self, neuron_id: NnsNeuronId) {
        self.0.remove(&neuron_id);
    }

    pub fn cleanup(&mut self) {
        // removes any leftover outstanding payments which are complete, in case they were missed before
        let mut keys_to_remove = vec![];
        self.0.iter().for_each(|(&key, val)| {
            if val.all_complete() {
                keys_to_remove.push(key)
            }
        });
        keys_to_remove
            .iter()
            .for_each(|&neuron_id| self.remove_from_list(neuron_id))
    }

    pub fn insert(
        &mut self,
        neuron_id: NnsNeuronId,
        payment: PaymentsList,
    ) -> Result<(), PaymentsList> {
        if let Some(payment) = self.0.get(&neuron_id) {
            Err(payment.clone())
        } else {
            self.0.insert(neuron_id, payment);
            Ok(())
        }
    }

    pub fn update_status_of_entry_in_list(
        &mut self,
        neuron_id: NnsNeuronId,
        account: Account,
        status: PaymentStatus,
    ) {
        match self.0.get_mut(&neuron_id) {
            Some(entry) => entry.update_status(account, status),
            None => (),
        }
    }

    /// See `PaymentsList::reconcile`. `None` when the neuron has no list.
    pub fn reconcile(
        &mut self,
        neuron_id: NnsNeuronId,
        stake_e8s: u64,
        now: TimestampMillis,
    ) -> Option<NextPayment> {
        self.0
            .get_mut(&neuron_id)
            .map(|list| list.reconcile(stake_e8s, now))
    }

    pub fn neuron_ids(&self) -> Vec<NnsNeuronId> {
        let mut ids: Vec<NnsNeuronId> = self.0.keys().copied().collect();
        ids.sort();
        ids
    }
}

#[serde_as]
#[derive(Deserialize, Serialize, CandidType, Clone, PartialEq, Eq, Debug)]
pub struct PaymentsList {
    #[serde_as(as = "Vec<(_, _)>")]
    // needed to have it corrected serialised for the /metrics http endpoint
    pub list: HashMap<Account, Payment>,
    /// The payments of this list are made one at a time in `accounts_in_order`, each only after
    /// the stake of the neuron shows the previous one. Lists stored by earlier versions were paid
    /// in no fixed order and don't have it set until their stake shows that none of their open
    /// payments was made.
    #[serde(default)]
    pub paid_in_order: bool,
}

/// What to do next for a payment list, given the stake of its neuron.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextPayment {
    /// Send the disburse for this payment.
    Send { account: Account, amount_e8s: u64 },
    /// The disburse for this payment was sent and the stake doesn't show it yet.
    Wait { account: Account },
    /// All payments are made.
    Done,
    /// The neuron has no stake left, but payments are still open. They can't be made any more.
    NoStakeLeft,
    /// The stake fits no state the list can be in, so nothing is sent.
    Mismatch { stake_e8s: u64, open_e8s: u64 },
}

impl PaymentsList {
    pub fn new(list: Vec<(Account, u64)>) -> Self {
        let map: HashMap<Account, Payment> = list
            .into_iter()
            .map(|(account, amount)| (account, Payment::new(amount)))
            .collect();
        Self {
            list: map,
            paid_in_order: true,
        }
    }

    /// The accounts of the payments that are not complete yet, in the order they are paid.
    pub fn open_accounts(&self) -> Vec<Account> {
        self.accounts_in_order()
            .into_iter()
            .filter(|account| !self.list[account].is_complete())
            .collect()
    }

    /// Brings the statuses in line with the stake of the neuron and says what to do next.
    ///
    /// A partial disburse lowers the stake of a neuron by exactly its amount (the ledger fee is
    /// taken out of that amount). The payments are made one at a time in `accounts_in_order`, so
    /// the stake covers the sum of the open payments until the first open payment is made, and
    /// then drops by its amount. Anyone can add stake to a neuron, so the stake may be higher than
    /// that; it only goes down through disburses. A status is never trusted on its own: a payment
    /// counts as made only when the stake shows it, and it is sent again only when its earlier
    /// disburse can't be executed any more and the stake still covers all open payments. So a
    /// payment can be made twice only when stake was added after it, and only out of that stake.
    pub fn reconcile(&mut self, stake_e8s: u64, now: TimestampMillis) -> NextPayment {
        loop {
            let open = self.open_accounts();
            let Some(&first) = open.first() else {
                return NextPayment::Done;
            };
            let first_payment = self.list[&first].clone();
            if first_payment.amount == 0 {
                self.update_status(first, PaymentStatus::Complete);
                continue;
            }
            let open_e8s = open.iter().fold(0u64, |sum, account| {
                sum.saturating_add(self.list[account].amount)
            });

            if stake_e8s >= open_e8s {
                // None of the open payments was made, so from here on they follow the order. Stake
                // above the open payments was added after the list was made and stays in the
                // neuron.
                self.paid_in_order = true;
                return match first_payment.status {
                    PaymentStatus::Sent(sent_at)
                        if now < sent_at.saturating_add(SENT_PAYMENT_EXPIRY_MS) =>
                    {
                        NextPayment::Wait { account: first }
                    }
                    _ => {
                        // Not sent yet, or sent so long ago that the message expired unexecuted.
                        self.update_status(first, PaymentStatus::Pending);
                        NextPayment::Send {
                            account: first,
                            amount_e8s: first_payment.amount,
                        }
                    }
                };
            }

            // The stake dropped by the first payment (or by less, when stake was added since).
            // Lists stored by earlier versions have no sent payments and the order of their
            // payments is not known, so for them a drop decides nothing.
            if self.paid_in_order
                && first_payment.is_sent()
                && stake_e8s >= open_e8s - first_payment.amount
            {
                self.update_status(first, PaymentStatus::Complete);
                continue;
            }

            if stake_e8s == 0 {
                return NextPayment::NoStakeLeft;
            }
            return NextPayment::Mismatch {
                stake_e8s,
                open_e8s,
            };
        }
    }
    pub fn all_complete(&self) -> bool {
        self.list.iter().all(|(_, payment)| payment.is_complete())
    }
    pub fn has_some(&self) -> bool {
        self.list.len() > 0
    }
    pub fn has_none(&self) -> bool {
        !self.has_some()
    }

    /// The order in which the payments of a list are made. A `HashMap` has no stable iteration
    /// order, so the accounts are sorted.
    pub fn accounts_in_order(&self) -> Vec<Account> {
        let mut accounts: Vec<Account> = self.list.keys().copied().collect();
        accounts.sort();
        accounts
    }

    pub fn update_status(&mut self, account: Account, status: PaymentStatus) {
        if let Some(payment) = self.list.get_mut(&account) {
            payment.update_status(status)
        }
    }

    /// The payments that are not complete, with amount and status, for logs.
    pub fn describe_open_payments(&self) -> String {
        self.open_accounts()
            .iter()
            .map(|account| {
                let payment = &self.list[account];
                format!("{account}: {} e8s {:?}", payment.amount, payment.status)
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Deserialize, Serialize, CandidType, Clone, PartialEq, Eq, Debug)]
pub struct Payment {
    amount: u64,
    status: PaymentStatus,
}

impl Payment {
    pub fn new(amount: u64) -> Self {
        Self {
            amount,
            status: PaymentStatus::Pending,
        }
    }
    pub fn update_status(&mut self, status: PaymentStatus) {
        self.status = status;
    }
    pub fn is_complete(&self) -> bool {
        self.status == PaymentStatus::Complete
    }
    pub fn is_sent(&self) -> bool {
        matches!(self.status, PaymentStatus::Sent(_))
    }
    pub fn get_amount(&self) -> u64 {
        self.amount
    }
    pub fn status(&self) -> &PaymentStatus {
        &self.status
    }
}

#[derive(Deserialize, Serialize, CandidType, Clone, PartialEq, Eq, Debug)]
pub enum PaymentStatus {
    Pending,
    /// The disburse was sent at this time (milliseconds), or the canister tried to send it and
    /// does not know whether it was accepted. The payment is complete once the stake shows it.
    Sent(TimestampMillis),
    Complete,
}
#[cfg(test)]
mod tests {
    use crate::testing::dummies::dummy_account;

    use super::*;

    #[test]
    fn test_get_outstanding_payments() {
        let mut list = OutstandingPaymentsList::default();
        let neuron_id = 1;
        let payments = PaymentsList::new(vec![(dummy_account(None), 100)]);
        let _ = list.insert(neuron_id, payments.clone());

        assert_eq!(list.get_outstanding_payments(neuron_id), Some(payments));
        assert_eq!(list.get_outstanding_payments(2), None);
    }

    #[test]
    fn test_remove_from_list() {
        let mut list = OutstandingPaymentsList::default();
        let neuron_id = 1;
        let payments = PaymentsList::new(vec![(dummy_account(None), 100)]);
        let _ = list.insert(neuron_id, payments.clone());

        list.remove_from_list(neuron_id);
        assert_eq!(list.get_outstanding_payments(neuron_id), None);
    }

    #[test]
    fn test_update_status_of_entry_in_list() {
        let mut list = OutstandingPaymentsList::default();
        let neuron_id = 1;
        let account = dummy_account(None);
        let payments = PaymentsList::new(vec![(account.clone(), 100)]);
        let _ = list.insert(neuron_id, payments.clone());

        assert_eq!(
            list.get_outstanding_payments(neuron_id).unwrap().list[&account].status,
            PaymentStatus::Pending
        );

        list.update_status_of_entry_in_list(neuron_id, account.clone(), PaymentStatus::Complete);

        assert_eq!(
            list.get_outstanding_payments(neuron_id).unwrap().list[&account].status,
            PaymentStatus::Complete
        );
    }

    #[test]
    fn test_new_outstanding_payments() {
        let account1 = dummy_account(None);
        let account2 = dummy_account(Some([
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 1,
        ]));
        let list = PaymentsList::new(vec![(account1.clone(), 100), (account2.clone(), 200)]);

        assert_eq!(list.list[&account1].amount, 100);
        assert_eq!(list.list[&account1].status, PaymentStatus::Pending);
        assert_eq!(list.list[&account2].amount, 200);
        assert_eq!(list.list[&account2].status, PaymentStatus::Pending);
    }

    #[test]
    fn test_all_complete() {
        let account1 = dummy_account(None);
        let account2 = dummy_account(Some([
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 1,
        ]));
        let mut list = PaymentsList::new(vec![(account1.clone(), 100), (account2.clone(), 200)]);

        assert_eq!(list.all_complete(), false);

        list.update_status(account1.clone(), PaymentStatus::Complete);
        assert_eq!(list.all_complete(), false);

        list.update_status(account2.clone(), PaymentStatus::Complete);
        assert_eq!(list.all_complete(), true);
    }

    #[test]
    fn test_has_some() {
        let account1 = dummy_account(None);
        let account2 = dummy_account(Some([
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 1,
        ]));
        let list = PaymentsList::new(vec![(account1.clone(), 100), (account2.clone(), 200)]);

        assert_eq!(list.has_some(), true);
    }

    #[test]
    fn test_accounts_in_order_is_sorted() {
        let accounts = vec![
            dummy_account(Some([3; 32])),
            dummy_account(None),
            dummy_account(Some([1; 32])),
            dummy_account(Some([2; 32])),
        ];
        let list = PaymentsList::new(accounts.iter().map(|a| (*a, 100)).collect());

        let mut expected = accounts.clone();
        expected.sort();
        assert_eq!(list.accounts_in_order(), expected);
        assert_eq!(list.accounts_in_order(), list.clone().accounts_in_order());
    }

    fn account(n: u8) -> Account {
        dummy_account(Some([n; 32]))
    }

    /// A list paid in order with these amounts; `account(n)` sorts before `account(n + 1)`.
    fn ordered_list(amounts: &[u64]) -> PaymentsList {
        PaymentsList::new(
            amounts
                .iter()
                .enumerate()
                .map(|(i, amount)| (account(i as u8 + 1), *amount))
                .collect(),
        )
    }

    const NOW: TimestampMillis = 1_800_000_000_000;

    #[test]
    fn new_list_sends_the_first_payment_in_order() {
        let mut list = ordered_list(&[300, 100, 600]);
        assert_eq!(
            list.reconcile(1_000, NOW),
            NextPayment::Send {
                account: account(1),
                amount_e8s: 300
            }
        );
        assert!(list
            .list
            .values()
            .all(|p| p.status == PaymentStatus::Pending));
    }

    #[test]
    fn sent_payment_waits_until_the_stake_shows_it() {
        let mut list = ordered_list(&[300, 100, 600]);
        list.update_status(account(1), PaymentStatus::Sent(NOW));

        assert_eq!(
            list.reconcile(1_000, NOW + 60_000),
            NextPayment::Wait {
                account: account(1)
            }
        );
        assert_eq!(list.list[&account(1)].status, PaymentStatus::Sent(NOW));

        assert_eq!(
            list.reconcile(700, NOW + 60_000),
            NextPayment::Send {
                account: account(2),
                amount_e8s: 100
            }
        );
        assert_eq!(list.list[&account(1)].status, PaymentStatus::Complete);
    }

    #[test]
    fn sent_payment_the_stake_never_shows_is_sent_again_after_expiry() {
        let mut list = ordered_list(&[300, 100, 600]);
        list.update_status(account(1), PaymentStatus::Sent(NOW));

        assert_eq!(
            list.reconcile(1_000, NOW + SENT_PAYMENT_EXPIRY_MS - 1),
            NextPayment::Wait {
                account: account(1)
            }
        );
        assert_eq!(
            list.reconcile(1_000, NOW + SENT_PAYMENT_EXPIRY_MS),
            NextPayment::Send {
                account: account(1),
                amount_e8s: 300
            }
        );
        assert_eq!(list.list[&account(1)].status, PaymentStatus::Pending);
    }

    #[test]
    fn list_is_done_when_the_last_payment_shows_in_the_stake() {
        let mut list = ordered_list(&[300, 100, 600]);
        list.update_status(account(1), PaymentStatus::Complete);
        list.update_status(account(2), PaymentStatus::Complete);
        list.update_status(account(3), PaymentStatus::Sent(NOW));

        assert_eq!(list.reconcile(0, NOW), NextPayment::Done);
        assert!(list.all_complete());
    }

    #[test]
    fn stake_that_shows_an_unsent_payment_is_a_mismatch() {
        let mut list = ordered_list(&[300, 100, 600]);
        let before = list.clone();

        assert_eq!(
            list.reconcile(700, NOW),
            NextPayment::Mismatch {
                stake_e8s: 700,
                open_e8s: 1_000
            }
        );
        assert_eq!(list, before);
    }

    #[test]
    fn stake_that_shows_more_than_one_payment_is_a_mismatch() {
        let mut list = ordered_list(&[300, 100, 600]);
        list.update_status(account(1), PaymentStatus::Sent(NOW));

        assert_eq!(
            list.reconcile(600, NOW),
            NextPayment::Mismatch {
                stake_e8s: 600,
                open_e8s: 1_000
            }
        );
        assert_eq!(list.list[&account(1)].status, PaymentStatus::Sent(NOW));
    }

    #[test]
    fn stake_added_to_the_neuron_does_not_stop_the_payments() {
        let mut list = ordered_list(&[300, 100, 600]);
        assert_eq!(
            list.reconcile(1_001, NOW),
            NextPayment::Send {
                account: account(1),
                amount_e8s: 300
            }
        );
        list.update_status(account(1), PaymentStatus::Sent(NOW));

        // 300 paid out, 50 added
        assert_eq!(
            list.reconcile(1_001 - 300 + 50, NOW + 1),
            NextPayment::Send {
                account: account(2),
                amount_e8s: 100
            }
        );
        assert_eq!(list.list[&account(1)].status, PaymentStatus::Complete);
    }

    #[test]
    fn payment_hidden_by_added_stake_is_sent_again_out_of_that_stake() {
        let mut list = ordered_list(&[300, 100, 600]);
        list.update_status(account(1), PaymentStatus::Sent(NOW));

        // 300 paid out and 300 added: the stake covers all open payments again.
        assert_eq!(
            list.reconcile(1_000, NOW + 1),
            NextPayment::Wait {
                account: account(1)
            }
        );
        assert_eq!(
            list.reconcile(1_000, NOW + SENT_PAYMENT_EXPIRY_MS),
            NextPayment::Send {
                account: account(1),
                amount_e8s: 300
            }
        );
    }

    #[test]
    fn open_payments_without_stake_left() {
        let mut list = ordered_list(&[300, 100, 600]);
        list.update_status(account(1), PaymentStatus::Sent(NOW));
        assert_eq!(list.reconcile(0, NOW), NextPayment::NoStakeLeft);
    }

    #[test]
    fn equal_amounts_are_paid_one_after_the_other() {
        let mut list = ordered_list(&[500, 500, 500]);
        let mut stake = 1_500;
        let mut paid = vec![];
        for round in 0..3 {
            match list.reconcile(stake, NOW + round) {
                NextPayment::Send {
                    account,
                    amount_e8s,
                } => {
                    list.update_status(account, PaymentStatus::Sent(NOW + round));
                    stake -= amount_e8s;
                    paid.push(account);
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(paid, vec![account(1), account(2), account(3)]);
        assert_eq!(list.reconcile(stake, NOW + 3), NextPayment::Done);
    }

    /// The list of neuron 13989127570425086474 as version 1.1.8 left it: two payments marked
    /// pending although they were made, and no stake left.
    #[test]
    fn stored_list_without_stake_left() {
        let r7prb = account(4);
        let five_aybl = account(1);
        let atslz = account(2);
        let iyehc = account(3);
        let mut list = PaymentsList {
            list: HashMap::from([
                (r7prb, Payment::new(971_197_885)),
                (five_aybl, Payment::new(32_049_530_170)),
                (atslz, Payment::new(32_049_530_170)),
                (iyehc, Payment::new(32_049_530_170)),
            ]),
            paid_in_order: false,
        };
        list.update_status(r7prb, PaymentStatus::Complete);
        list.update_status(iyehc, PaymentStatus::Complete);

        assert_eq!(list.reconcile(0, NOW), NextPayment::NoStakeLeft);
        assert_eq!(list.list[&five_aybl].status, PaymentStatus::Pending);
        assert_eq!(list.list[&atslz].status, PaymentStatus::Pending);
    }

    #[test]
    fn stored_list_is_paid_in_order_once_the_stake_shows_no_open_payment_was_made() {
        let mut list = ordered_list(&[300, 100, 600]);
        list.paid_in_order = false;
        list.update_status(account(1), PaymentStatus::Complete);

        assert_eq!(
            list.reconcile(700, NOW),
            NextPayment::Send {
                account: account(2),
                amount_e8s: 100
            }
        );
        assert!(list.paid_in_order);
    }

    #[test]
    fn stored_list_whose_stake_shows_some_open_payments_is_a_mismatch() {
        let mut list = ordered_list(&[300, 100, 600]);
        list.paid_in_order = false;
        let before = list.clone();

        assert_eq!(
            list.reconcile(600, NOW),
            NextPayment::Mismatch {
                stake_e8s: 600,
                open_e8s: 1_000
            }
        );
        assert_eq!(list, before);
    }

    #[test]
    fn zero_amount_needs_no_payment() {
        let mut list = ordered_list(&[0, 100]);
        assert_eq!(
            list.reconcile(100, NOW),
            NextPayment::Send {
                account: account(2),
                amount_e8s: 100
            }
        );
        assert!(list.list[&account(1)].is_complete());
    }

    /// The state of version 1.1.8 has no `paid_in_order` and only the statuses `Pending` and
    /// `Complete`; it must still load.
    #[test]
    fn list_stored_by_the_previous_version_loads() {
        #[derive(Serialize)]
        enum OldPaymentStatus {
            Pending,
            Complete,
        }
        #[derive(Serialize)]
        struct OldPayment {
            amount: u64,
            status: OldPaymentStatus,
        }
        #[serde_as]
        #[derive(Serialize)]
        struct OldPaymentsList {
            #[serde_as(as = "Vec<(_, _)>")]
            list: HashMap<Account, OldPayment>,
        }
        #[derive(Serialize)]
        struct OldOutstandingPaymentsList(HashMap<NnsNeuronId, OldPaymentsList>);

        let old = OldOutstandingPaymentsList(HashMap::from([(
            13_989_127_570_425_086_474,
            OldPaymentsList {
                list: HashMap::from([
                    (
                        account(1),
                        OldPayment {
                            amount: 32_049_530_170,
                            status: OldPaymentStatus::Pending,
                        },
                    ),
                    (
                        account(2),
                        OldPayment {
                            amount: 971_197_885,
                            status: OldPaymentStatus::Complete,
                        },
                    ),
                ]),
            },
        )]));
        let mut bytes = Vec::new();
        bity_ic_serializer::serialize(&old, &mut bytes).unwrap();

        let loaded: OutstandingPaymentsList =
            bity_ic_serializer::deserialize(bytes.as_slice()).unwrap();
        let list = loaded
            .get_outstanding_payments(13_989_127_570_425_086_474)
            .unwrap();
        assert!(!list.paid_in_order);
        assert_eq!(list.list[&account(1)].status, PaymentStatus::Pending);
        assert_eq!(list.list[&account(1)].amount, 32_049_530_170);
        assert_eq!(list.list[&account(2)].status, PaymentStatus::Complete);
    }

    #[test]
    fn test_has_none() {
        let list = PaymentsList::new(vec![]);

        assert_eq!(list.has_none(), true);
    }

    #[test]
    fn test_update_status() {
        let account1 = dummy_account(None);
        let account2 = dummy_account(Some([
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 1,
        ]));
        let mut list = PaymentsList::new(vec![(account1.clone(), 100), (account2.clone(), 200)]);

        list.update_status(account1.clone(), PaymentStatus::Complete);
        assert_eq!(list.list[&account1].status, PaymentStatus::Complete);

        list.update_status(account2.clone(), PaymentStatus::Pending);
        assert_eq!(list.list[&account2].status, PaymentStatus::Pending);
    }
}
