import {
  ActorSubclass,
  ReplicaRejectCode,
  UpdateCallRejectedError,
} from "@dfinity/agent";
import { Buffer } from "buffer";
import { ConfirmParticipationResult } from "./interfaces";
import { ConfirmParticipationOutcome } from "./participation";

// The canister's inspect_message turns away a confirmation from the anonymous
// principal before it runs (reject code 4, IC0406). The dashboard sends no other
// message it turns away, so this means the login has expired. agent-js resets the
// prototype of its errors to AgentError, so `instanceof UpdateCallRejectedError`
// is always false: read the fields instead.
const isRejectedAsAnonymous = (err: unknown): boolean => {
  const rejection = err as Partial<UpdateCallRejectedError> | null;
  return (
    rejection?.reject_code === ReplicaRejectCode.CanisterReject &&
    rejection?.error_code === "IC0406"
  );
};

// Confirms every GOLDAO neuron on which the caller's principal has a permission.
const confirm_participation = async (
  actor: ActorSubclass
): Promise<ConfirmParticipationOutcome> => {
  let result: ConfirmParticipationResult;
  try {
    result = (await actor.confirm_participation()) as ConfirmParticipationResult;
  } catch (err) {
    if (isRejectedAsAnonymous(err)) {
      return { ok: false, failure: { kind: "AnonymousCaller" } };
    }
    throw err;
  }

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
  if ("NotActive" in error) return { ok: false, failure: { kind: "NotActive" } };
  if ("NoNeurons" in error) return { ok: false, failure: { kind: "NoNeurons" } };
  return { ok: false, failure: { kind: "AnonymousCaller" } };
};

export default confirm_participation;
