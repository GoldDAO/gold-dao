import { ActorSubclass } from "@dfinity/agent";
import { Buffer } from "buffer";
import { GetParticipationStatusResponse } from "./interfaces";
import { ParticipationStatus } from "./participation";

const fromOpt = (value: [] | [bigint]): number | null =>
  value.length ? Number(value[0]) : null;

const get_participation_status = async (
  actor: ActorSubclass,
  neuronIds: string[]
): Promise<ParticipationStatus> => {
  const response = (await actor.get_participation_status({
    neuron_ids: neuronIds.map((id) => ({
      id: [...Uint8Array.from(Buffer.from(id, "hex"))],
    })),
  })) as GetParticipationStatusResponse;

  return {
    now: Number(response.now),
    enforcementStart: fromOpt(response.enforcement_start),
    confirmationValidUntil: fromOpt(response.confirmation_valid_until),
    decayPeriodMs: Number(response.decay_period_ms),
    neurons: response.neurons.map((neuron) => ({
      neuronId: Buffer.from(Uint8Array.from(neuron.neuron_id.id)).toString("hex"),
      confirmedUntil: fromOpt(neuron.confirmed_until),
      expiresAt: fromOpt(neuron.expires_at),
      rewardShareBps: neuron.reward_share_bps,
      rewardEligible: neuron.reward_eligible,
    })),
  };
};

export default get_participation_status;
