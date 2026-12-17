/*!
# Neurons by principal

The neurons on which each principal holds a permission, as SNS governance listed them
at the last daily sync. `confirm_participation` reads it instead of asking SNS
governance, whose `list_neurons` returns at most 100 neurons of a principal and can't
page past them.

A principal counts for a neuron whatever its permissions are, the same rule SNS
governance applies to `list_neurons` with `of_principal`.
*/

use candid::Principal;
use serde::{Deserialize, Serialize};
use sns_governance_canister::types::{Neuron, NeuronId};
use std::collections::{btree_map, BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize, Default)]
pub struct NeuronIndex {
    /// The principals that hold a permission on each neuron.
    principals_of_neuron: BTreeMap<NeuronId, BTreeSet<Principal>>,
    /// The neurons on which each principal holds a permission: `principals_of_neuron`
    /// the other way round.
    neurons_of_principal: BTreeMap<Principal, BTreeSet<NeuronId>>,
}

impl NeuronIndex {
    /// Records the principals that hold a permission on `neuron` now, in place of
    /// those recorded before.
    pub fn update(&mut self, neuron: &Neuron) {
        let Some(neuron_id) = &neuron.id else {
            return;
        };
        let principals: BTreeSet<Principal> = neuron
            .permissions
            .iter()
            .filter_map(|permission| permission.principal)
            .collect();
        if self.principals_of_neuron.get(neuron_id) == Some(&principals) {
            return;
        }

        let previous = if principals.is_empty() {
            self.principals_of_neuron.remove(neuron_id)
        } else {
            self.principals_of_neuron
                .insert(neuron_id.clone(), principals.clone())
        }
        .unwrap_or_default();

        for removed in previous.difference(&principals) {
            if let btree_map::Entry::Occupied(mut entry) = self.neurons_of_principal.entry(*removed)
            {
                entry.get_mut().remove(neuron_id);
                if entry.get().is_empty() {
                    entry.remove();
                }
            }
        }
        for added in principals.difference(&previous) {
            self.neurons_of_principal
                .entry(*added)
                .or_default()
                .insert(neuron_id.clone());
        }
    }

    /// The neurons on which `principal` holds a permission, in ascending order.
    pub fn neurons_of(&self, principal: &Principal) -> Vec<NeuronId> {
        self.neurons_of_principal
            .get(principal)
            .map(|neuron_ids| neuron_ids.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn number_of_neurons(&self) -> usize {
        self.principals_of_neuron.len()
    }

    pub fn number_of_principals(&self) -> usize {
        self.neurons_of_principal.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sns_governance_canister::types::NeuronPermission;

    fn principal(n: u8) -> Principal {
        Principal::from_slice(&[n])
    }

    fn neuron(n: u8, principals: &[Principal]) -> Neuron {
        let mut neuron = Neuron::default();
        neuron.id = Some(NeuronId { id: vec![n; 32] });
        neuron.permissions = principals
            .iter()
            .map(|principal| NeuronPermission {
                principal: Some(*principal),
                permission_type: vec![3, 4],
            })
            .collect();
        neuron
    }

    fn id(n: u8) -> NeuronId {
        NeuronId { id: vec![n; 32] }
    }

    #[test]
    fn lists_every_neuron_of_a_principal() {
        let (alice, bob) = (principal(1), principal(2));
        let mut index = NeuronIndex::default();
        for n in 0..150 {
            index.update(&neuron(n, &[alice]));
        }
        index.update(&neuron(200, &[alice, bob]));

        assert_eq!(index.neurons_of(&alice).len(), 151);
        assert_eq!(index.neurons_of(&bob), vec![id(200)]);
        assert_eq!(index.neurons_of(&principal(3)), vec![]);
        assert_eq!(index.number_of_neurons(), 151);
        assert_eq!(index.number_of_principals(), 2);
    }

    #[test]
    fn a_removed_permission_leaves_the_index() {
        let (alice, bob) = (principal(1), principal(2));
        let mut index = NeuronIndex::default();
        index.update(&neuron(0, &[alice, bob]));
        index.update(&neuron(1, &[bob]));

        index.update(&neuron(0, &[alice]));
        assert_eq!(index.neurons_of(&alice), vec![id(0)]);
        assert_eq!(index.neurons_of(&bob), vec![id(1)]);

        index.update(&neuron(1, &[]));
        assert_eq!(index.neurons_of(&bob), vec![]);
        assert_eq!(index.number_of_principals(), 1);
        assert_eq!(index.number_of_neurons(), 1);
    }

    #[test]
    fn a_permission_without_a_principal_or_a_neuron_without_an_id_is_skipped() {
        let alice = principal(1);
        let mut index = NeuronIndex::default();
        let mut without_principal = neuron(0, &[alice]);
        without_principal.permissions.push(NeuronPermission {
            principal: None,
            permission_type: vec![3],
        });
        index.update(&without_principal);
        let mut without_id = neuron(1, &[alice]);
        without_id.id = None;
        index.update(&without_id);

        assert_eq!(index.neurons_of(&alice), vec![id(0)]);
    }
}
