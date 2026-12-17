// Confirmation of participation (SNS proposal 428), as the dashboard uses it.
// Times are milliseconds since the Unix epoch, neuron IDs are hex strings.

export type NeuronParticipationStatus = {
  neuronId: string;
  confirmedUntil: number | null;
  // When the neuron's rewards start to fall, null while no enforcement start is set.
  expiresAt: number | null;
  // Share of the maturity gain that counts towards rewards now, 10_000 is 100%.
  rewardShareBps: number;
  // Whether the neuron met the conditions for rewards (dissolve delay of two years,
  // not dissolving) at the last daily update. If not, it earns nothing either way.
  rewardEligible: boolean;
};

export type ParticipationStatus = {
  now: number;
  // null while the canister has no enforcement start: then confirmations are not open.
  enforcementStart: number | null;
  // Until when a confirmation made now would be valid.
  confirmationValidUntil: number | null;
  decayPeriodMs: number;
  neurons: NeuronParticipationStatus[];
};

export type ConfirmParticipationFailure =
  | { kind: "NotActive" }
  | { kind: "RateLimited"; retryAt: number }
  | { kind: "NoNeurons" }
  | { kind: "AnonymousCaller" };

export type ConfirmParticipationOutcome =
  | { ok: true; neuronIds: string[]; confirmedUntil: number }
  | { ok: false; failure: ConfirmParticipationFailure };
