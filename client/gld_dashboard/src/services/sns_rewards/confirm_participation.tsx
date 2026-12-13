import { ActorSubclass } from "@dfinity/agent";
import { Buffer } from "buffer";
import { ConfirmParticipationResult } from "./interfaces";
import { ConfirmParticipationOutcome } from "./participation";

// Confirms every GOLDAO neuron on which the caller's principal has a permission.
const confirm_participation = async (
  actor: ActorSubclass
): Promise<ConfirmParticipationOutcome> => {
  const result =
    (await actor.confirm_participation()) as ConfirmParticipationResult;

  if ("Ok" in result) {
    return {
      ok: true,
      neuronIds: result.Ok.neuron_ids.map((neuronId) =>
        Buffer.from(Uint8Array.from(neuronId.id)).toString("hex")
      ),
      confirmedUntil: Number(result.Ok.confirmed_until),
    };
  }
  const error = result.Err;
  if ("RateLimited" in error) {
    return {
      ok: false,
      failure: {
        kind: "RateLimited",
        retryAt: Number(error.RateLimited.retry_at),
      },
    };
  }
  if ("InternalError" in error) {
    return {
      ok: false,
      failure: { kind: "InternalError", message: error.InternalError },
    };
  }
  if ("NotActive" in error) return { ok: false, failure: { kind: "NotActive" } };
  if ("AlreadyInProgress" in error) {
    return { ok: false, failure: { kind: "AlreadyInProgress" } };
  }
  if ("NoNeurons" in error) return { ok: false, failure: { kind: "NoNeurons" } };
  return { ok: false, failure: { kind: "AnonymousCaller" } };
};

export default confirm_participation;
