import { useMemo } from "react";
import { useQuery } from "@tanstack/react-query";
import { Actor } from "@dfinity/agent";
import { useAuth } from "@auth/index";
import { idlFactory } from "@services/sns_rewards/idlFactory";
import get_participation_status from "@services/sns_rewards/get_participation_status";
import { ParticipationStatus } from "@services/sns_rewards/participation";
import useFetchUserNeuronsList from "@services/sns_governance/hooks/useFetchUserNeuronsList";
import {
  SNS_GOVERNANCE_CANISTER_ID,
  SNS_REWARDS_CANISTER_ID,
} from "@constants";

// The canister answers for at most this many neurons per call.
const MAX_NEURON_IDS = 500;
// The status changes at the daily update and with a confirmation, which refetches
// it, so there is no need to ask again on every focus of the window.
const STALE_TIME_MS = 5 * 60 * 1000;

// Participation status of the connected user's neurons. Fails while the rewards
// canister does not offer get_participation_status yet.
const useUserParticipation = () => {
  const { unauthenticatedAgent, isConnected, principalId } = useAuth();

  const neurons = useFetchUserNeuronsList(
    SNS_GOVERNANCE_CANISTER_ID,
    unauthenticatedAgent,
    {
      owner: principalId,
      enabled: !!unauthenticatedAgent && isConnected && !!principalId,
    }
  );

  const neuronIds = useMemo(
    () => (neurons.data ?? []).map((neuron) => neuron.id),
    [neurons.data]
  );

  return useQuery({
    queryKey: ["PARTICIPATION_STATUS", principalId, neuronIds],
    queryFn: async (): Promise<ParticipationStatus> => {
      const actor = Actor.createActor(idlFactory, {
        agent: unauthenticatedAgent,
        canisterId: SNS_REWARDS_CANISTER_ID,
      });
      const chunks: string[][] = [];
      for (let i = 0; i < neuronIds.length; i += MAX_NEURON_IDS) {
        chunks.push(neuronIds.slice(i, i + MAX_NEURON_IDS));
      }
      const results = await Promise.all(
        chunks.map((chunk) => get_participation_status(actor, chunk))
      );
      return {
        ...results[0],
        neurons: results.flatMap((result) => result.neurons),
      };
    },
    // While the neuron list shows the previous principal's neurons after a switch
    // of account, wait for the new list instead of asking for the old neurons.
    enabled:
      isConnected &&
      !!unauthenticatedAgent &&
      !neurons.isPlaceholderData &&
      neuronIds.length > 0,
    staleTime: STALE_TIME_MS,
    retry: 1,
  });
};

export default useUserParticipation;
