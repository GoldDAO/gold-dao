import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Actor } from "@dfinity/agent";
import { useAuth } from "@auth/index";
import { idlFactory } from "@services/sns_rewards/idlFactory";
import confirm_participation from "@services/sns_rewards/confirm_participation";
import { SNS_REWARDS_CANISTER_ID } from "@constants";

const useConfirmParticipation = () => {
  const { authenticatedAgent } = useAuth();
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: async () => {
      const actor = Actor.createActor(idlFactory, {
        agent: authenticatedAgent,
        canisterId: SNS_REWARDS_CANISTER_ID,
      });
      return confirm_participation(actor);
    },
    onError: (err) => {
      console.error(err);
    },
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: ["PARTICIPATION_STATUS"] });
    },
  });
};

export default useConfirmParticipation;
