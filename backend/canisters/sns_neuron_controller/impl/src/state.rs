use crate::types::neuron_manager::NeuronConfig;
use crate::types::neuron_manager::NeuronManager;
use crate::types::neuron_manager::NeuronManagerEnum;
use crate::types::neuron_manager::Neurons;
use crate::types::neuron_metrics::NeuronWithMetric;
use crate::types::{OgyManager, WtnManager};
use bity_ic_canister_state_macros::canister_state;
use bity_ic_types::BuildVersion;
use candid::{CandidType, Principal};
use serde::{Deserialize, Serialize};
use sns_governance_canister::types::{Neuron, NeuronId};
use sns_neuron_controller_api_canister::init::OgyManagerConfig;
use sns_neuron_controller_api_canister::init::WtnManagerConfig;
use sns_neuron_controller_api_canister::list_neurons_type::NeuronList;
use sns_neuron_controller_api_canister::neuron_type::NeuronType;
use std::collections::BTreeSet;
use types::CanisterId;
use types::TimestampMillis;
use utils::{
    env::{CanisterEnv, Environment},
    memory::MemorySize,
};

canister_state!(RuntimeState);

#[derive(Serialize, Deserialize)]
pub struct RuntimeState {
    pub env: CanisterEnv,
    pub data: Data,
}

impl RuntimeState {
    pub fn new(env: CanisterEnv, data: Data) -> Self {
        Self { env, data }
    }
    pub fn metrics(&self) -> Metrics {
        Metrics {
            canister_info: CanisterInfo {
                now: self.env.now(),
                version: self.env.version(),
                commit_hash: self.env.commit_hash().to_string(),
                test_mode: self.env.is_test_mode(),
                memory_used: MemorySize::used(),
                cycles_balance_in_tc: self.env.cycles_balance_in_tc(),
            },
            authorized_principals: self.data.authorized_principals.clone(),
            sns_rewards_canister_id: self.data.sns_rewards_canister_id,
            ogy_neuron_manager_config: OgyManagerConfig {
                ogy_sns_governance_canister_id: self
                    .data
                    .neuron_managers
                    .ogy
                    .get_sns_governance_canister_id(),
                ogy_sns_ledger_canister_id: self
                    .data
                    .neuron_managers
                    .ogy
                    .get_sns_ledger_canister_id(),
                ogy_sns_rewards_canister_id: self
                    .data
                    .neuron_managers
                    .ogy
                    .get_sns_rewards_canister_id(),
                ogy_rewards_threshold: self.data.neuron_managers.ogy.ogy_rewards_threshold.clone(),
            },
            ogy_neuron_manager_metrics: self.data.neuron_managers.ogy.get_neuron_metrics(),
            ogy_managed_neuron_ids: hex_ids(&self.data.neuron_managers.ogy.managed_neuron_ids),
            wtn_neuron_manager_config: WtnManagerConfig {
                wtn_sns_governance_canister_id: self
                    .data
                    .neuron_managers
                    .wtn
                    .get_sns_governance_canister_id(),
                wtn_sns_ledger_canister_id: self
                    .data
                    .neuron_managers
                    .wtn
                    .get_sns_ledger_canister_id(),
                icp_ledger: self.data.neuron_managers.wtn.icp_ledger,
                icp_rewards_threshold: self.data.neuron_managers.wtn.icp_rewards_threshold.clone(),
                wtn_rewards_threshold: self.data.neuron_managers.wtn.wtn_rewards_threshold.clone(),
            },
            wtn_neuron_manager_metrics: self.data.neuron_managers.wtn.get_neuron_metrics(),
            wtn_managed_neuron_ids: hex_ids(&self.data.neuron_managers.wtn.managed_neuron_ids),
        }
    }

    pub fn is_caller_governance_principal(&self) -> bool {
        let caller = self.env.caller();
        self.data.authorized_principals.contains(&caller)
    }
}

#[derive(CandidType, Serialize)]
pub struct Metrics {
    pub canister_info: CanisterInfo,
    pub authorized_principals: Vec<Principal>,
    pub sns_rewards_canister_id: Principal,
    pub ogy_neuron_manager_config: OgyManagerConfig,
    pub ogy_neuron_manager_metrics: Vec<NeuronWithMetric>,
    pub ogy_managed_neuron_ids: Vec<String>,
    pub wtn_neuron_manager_config: WtnManagerConfig,
    pub wtn_neuron_manager_metrics: Vec<NeuronWithMetric>,
    pub wtn_managed_neuron_ids: Vec<String>,
}

fn hex_ids(ids: &BTreeSet<NeuronId>) -> Vec<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

#[derive(CandidType, Deserialize, Serialize)]
pub struct CanisterInfo {
    pub now: TimestampMillis,
    pub test_mode: bool,
    pub version: BuildVersion,
    pub commit_hash: String,
    pub memory_used: MemorySize,
    pub cycles_balance_in_tc: u128,
}

#[derive(Serialize, Deserialize)]
pub struct Data {
    pub authorized_principals: Vec<Principal>,
    pub neuron_managers: NeuronManagers,
    pub sns_rewards_canister_id: CanisterId,
    /// Whether the managed neurons have been set up. A state saved before they existed
    /// reads as false; post_upgrade then takes them from the neurons fetched so far.
    #[serde(default)]
    pub managed_neurons_initialized: bool,
}

impl Data {
    pub fn new(
        authorized_principals: Vec<Principal>,
        ogy_manager_config: OgyManagerConfig,
        wtn_manager_config: WtnManagerConfig,
        sns_rewards_canister_id: CanisterId,
        now: TimestampMillis,
    ) -> Self {
        Self {
            authorized_principals,
            neuron_managers: NeuronManagers::init(ogy_manager_config, wtn_manager_config, now),
            sns_rewards_canister_id,
            managed_neurons_initialized: true,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct NeuronManagers {
    pub now: TimestampMillis,
    pub ogy: OgyManager,
    pub wtn: WtnManager,
}

impl NeuronManagers {
    pub fn init(
        ogy_manager_config: OgyManagerConfig,
        wtn_manager_config: WtnManagerConfig,
        now: TimestampMillis,
    ) -> Self {
        Self {
            now,
            ogy: ogy_manager_config.into(),
            wtn: wtn_manager_config.into(),
        }
    }

    pub fn get_neurons(&self) -> NeuronList {
        NeuronList {
            ogy_neurons: self.ogy.neurons.all_neurons.clone(),
            wtn_neurons: self.wtn.neurons.all_neurons.clone(),
        }
    }

    pub fn get_neuron_manager(&self, neuron_type: NeuronType) -> Option<NeuronManagerEnum> {
        match neuron_type {
            NeuronType::OGY => Some(NeuronManagerEnum::OgyManager(self.ogy.clone())),
            NeuronType::WTN => Some(NeuronManagerEnum::WtnManager(self.wtn.clone())),
        }
    }

    pub fn managed_neuron_ids(&self, neuron_type: &NeuronType) -> Vec<NeuronId> {
        match neuron_type {
            NeuronType::OGY => self.ogy.managed_neuron_ids.iter().cloned().collect(),
            NeuronType::WTN => self.wtn.managed_neuron_ids.iter().cloned().collect(),
        }
    }

    /// Adds `add` to the managed neurons of `neuron_type`, then takes `remove` off them,
    /// and returns the managed neurons after the change. A neuron taken off also leaves
    /// the fetched neurons, so no job acts on it any more.
    pub fn update_managed_neurons(
        &mut self,
        neuron_type: &NeuronType,
        add: Vec<NeuronId>,
        remove: Vec<NeuronId>,
    ) -> Vec<NeuronId> {
        let (managed, fetched) = self.managed_and_fetched_mut(neuron_type);
        managed.extend(add);
        for neuron_id in &remove {
            managed.remove(neuron_id);
        }
        retain_managed(fetched, managed);
        managed.iter().cloned().collect()
    }

    /// Stores the neurons a job has just fetched for `neuron_type` and returns what was
    /// stored. Only neurons that are still managed are kept: governance can change the
    /// set while the job waits on SNS governance. The job writes back nothing else, so a
    /// config change made in the meantime stays.
    pub fn store_fetched_neurons(
        &mut self,
        neuron_type: &NeuronType,
        mut neurons: Neurons,
        now: TimestampMillis,
    ) -> Neurons {
        let (managed, fetched) = self.managed_and_fetched_mut(neuron_type);
        retain_managed(&mut neurons, managed);
        *fetched = neurons.clone();
        self.now = now;
        neurons
    }

    /// Sets the managed neurons from the neurons fetched before managed neurons existed
    /// (when the jobs listed every neuron that had this canister among its principals).
    /// Only neurons that list `canister_id` first are taken: SNS governance gives the
    /// principal that claims a neuron the first entry, and principals added later come
    /// after it. A neuron someone else claimed and put this canister on is left out.
    /// The metrics show the result; governance corrects it with `update_managed_neurons`.
    pub fn init_managed_neurons_from_fetched(&mut self, canister_id: CanisterId) {
        for neuron_type in [NeuronType::OGY, NeuronType::WTN] {
            let (managed, fetched) = self.managed_and_fetched_mut(&neuron_type);
            *managed = neurons_claimed_by(&fetched.all_neurons, canister_id);
            retain_managed(fetched, managed);
        }
    }

    fn managed_and_fetched_mut(
        &mut self,
        neuron_type: &NeuronType,
    ) -> (&mut BTreeSet<NeuronId>, &mut Neurons) {
        match neuron_type {
            NeuronType::OGY => (&mut self.ogy.managed_neuron_ids, &mut self.ogy.neurons),
            NeuronType::WTN => (&mut self.wtn.managed_neuron_ids, &mut self.wtn.neurons),
        }
    }
}

fn retain_managed(neurons: &mut Neurons, managed: &BTreeSet<NeuronId>) {
    neurons
        .all_neurons
        .retain(|neuron| neuron.id.as_ref().is_some_and(|id| managed.contains(id)));
}

fn neurons_claimed_by(neurons: &[Neuron], canister_id: CanisterId) -> BTreeSet<NeuronId> {
    neurons
        .iter()
        .filter(|neuron| neuron.permissions.first().and_then(|p| p.principal) == Some(canister_id))
        .filter_map(|neuron| neuron.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use candid::Nat;
    use sns_governance_canister::types::NeuronPermission;

    fn canister() -> CanisterId {
        Principal::from_text("54vkq-taaaa-aaaap-ahqra-cai").unwrap()
    }

    fn someone() -> Principal {
        Principal::from_slice(&[7; 29])
    }

    fn id(byte: u8) -> NeuronId {
        NeuronId { id: vec![byte; 32] }
    }

    fn neuron(byte: u8, principals: &[Principal], maturity: u64) -> Neuron {
        Neuron {
            id: Some(id(byte)),
            permissions: principals
                .iter()
                .map(|principal| NeuronPermission {
                    principal: Some(*principal),
                    permission_type: vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
                })
                .collect(),
            maturity_e8s_equivalent: maturity,
            ..Default::default()
        }
    }

    fn managers() -> NeuronManagers {
        NeuronManagers {
            now: 0,
            ogy: OgyManager::default(),
            wtn: WtnManager::default(),
        }
    }

    fn fetched_ids(neurons: &Neurons) -> Vec<NeuronId> {
        neurons
            .all_neurons
            .iter()
            .filter_map(|n| n.id.clone())
            .collect()
    }

    #[test]
    fn seeding_takes_only_neurons_the_canister_claimed() {
        let mut managers = managers();
        managers.ogy.neurons = Neurons::new(
            1,
            vec![
                neuron(1, &[canister(), someone()], 0),
                neuron(2, &[someone(), canister()], 0),
                neuron(3, &[], 0),
            ],
        );
        managers.wtn.neurons = Neurons::new(1, vec![neuron(4, &[canister()], 0)]);

        managers.init_managed_neurons_from_fetched(canister());

        assert_eq!(managers.managed_neuron_ids(&NeuronType::OGY), vec![id(1)]);
        assert_eq!(managers.managed_neuron_ids(&NeuronType::WTN), vec![id(4)]);
        assert_eq!(fetched_ids(&managers.ogy.neurons), vec![id(1)]);
        assert_eq!(fetched_ids(&managers.wtn.neurons), vec![id(4)]);
    }

    #[test]
    fn update_adds_and_removes_and_drops_removed_neurons() {
        let mut managers = managers();
        managers.update_managed_neurons(&NeuronType::WTN, vec![id(1), id(2)], vec![]);
        managers.wtn.neurons = Neurons::new(
            1,
            vec![neuron(1, &[canister()], 0), neuron(2, &[canister()], 0)],
        );

        let managed = managers.update_managed_neurons(&NeuronType::WTN, vec![id(3)], vec![id(1)]);

        assert_eq!(managed, vec![id(2), id(3)]);
        assert_eq!(fetched_ids(&managers.wtn.neurons), vec![id(2)]);
        assert!(managers.managed_neuron_ids(&NeuronType::OGY).is_empty());
    }

    #[test]
    fn storing_fetched_neurons_keeps_managed_ones_and_the_config() {
        let mut managers = managers();
        managers.update_managed_neurons(&NeuronType::OGY, vec![id(1)], vec![]);
        // A job cloned the manager, then governance changed the config and the set.
        let mut job_copy = managers.ogy.clone();
        managers.ogy.ogy_rewards_threshold = Nat::from(42_u64);
        managers.update_managed_neurons(&NeuronType::OGY, vec![id(2)], vec![]);
        job_copy.neurons = Neurons::new(
            5,
            vec![neuron(1, &[canister()], 7), neuron(9, &[canister()], 8)],
        );

        let stored = managers.store_fetched_neurons(&NeuronType::OGY, job_copy.neurons, 6);

        assert_eq!(fetched_ids(&stored), vec![id(1)]);
        assert_eq!(fetched_ids(&managers.ogy.neurons), vec![id(1)]);
        assert_eq!(managers.ogy.ogy_rewards_threshold, Nat::from(42_u64));
        assert_eq!(
            managers.managed_neuron_ids(&NeuronType::OGY),
            vec![id(1), id(2)]
        );
        assert_eq!(managers.now, 6);
    }

    #[test]
    fn a_state_saved_before_managed_neurons_reads_with_none() {
        // The OGY manager as 1.0.10 saved it.
        #[derive(Serialize)]
        struct OgyManagerV1_0_10 {
            ogy_sns_governance_canister_id: CanisterId,
            ogy_sns_ledger_canister_id: CanisterId,
            ogy_sns_rewards_canister_id: CanisterId,
            neurons: Neurons,
            ogy_rewards_threshold: Nat,
        }
        let saved = OgyManager::default();
        let old = OgyManagerV1_0_10 {
            ogy_sns_governance_canister_id: saved.ogy_sns_governance_canister_id,
            ogy_sns_ledger_canister_id: saved.ogy_sns_ledger_canister_id,
            ogy_sns_rewards_canister_id: saved.ogy_sns_rewards_canister_id,
            neurons: Neurons::new(1, vec![neuron(1, &[canister()], 0)]),
            ogy_rewards_threshold: saved.ogy_rewards_threshold,
        };
        let mut bytes = Vec::new();
        bity_ic_serializer::serialize(&old, &mut bytes).unwrap();

        let read: OgyManager = bity_ic_serializer::deserialize(bytes.as_slice()).unwrap();

        assert!(read.managed_neuron_ids.is_empty());
        assert_eq!(fetched_ids(&read.neurons), vec![id(1)]);

        // Data as 1.0.10 saved it: post_upgrade sees the flag unset and seeds once.
        #[derive(Serialize)]
        struct DataV1_0_10 {
            authorized_principals: Vec<Principal>,
            neuron_managers: NeuronManagers,
            sns_rewards_canister_id: CanisterId,
        }
        let old = DataV1_0_10 {
            authorized_principals: vec![someone()],
            neuron_managers: managers(),
            sns_rewards_canister_id: canister(),
        };
        let mut bytes = Vec::new();
        bity_ic_serializer::serialize(&old, &mut bytes).unwrap();

        let read: Data = bity_ic_serializer::deserialize(bytes.as_slice()).unwrap();

        assert!(!read.managed_neurons_initialized);
        assert_eq!(read.authorized_principals, vec![someone()]);
    }
}
