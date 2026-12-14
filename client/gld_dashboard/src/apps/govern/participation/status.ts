// What the dashboard shows about the confirmation of participation (SNS proposal 428).
// Only type imports here, so the logic runs in plain Node for tests.
import type {
  NeuronParticipationStatus,
  ParticipationStatus,
} from "@services/sns_rewards/participation";

export type NeuronParticipationState =
  // Full rewards; confirming now would not change anything.
  | { kind: "confirmed"; until: number }
  // Full rewards until `deadline`; confirming now extends them.
  | { kind: "due"; deadline: number }
  // Rewards fall and reach zero at `zeroAt`.
  | { kind: "falling"; rewardShareBps: number; zeroAt: number }
  | { kind: "stopped" }
  // Earns no rewards whether confirmed or not: dissolve delay below two years,
  // dissolving, or not seen by the daily update yet.
  | { kind: "ineligible" };

export const neuronParticipationState = (
  neuron: NeuronParticipationStatus,
  status: ParticipationStatus
): NeuronParticipationState | null => {
  const expiresAt = neuron.expiresAt;
  if (expiresAt === null) return null;
  if (!neuron.rewardEligible) return { kind: "ineligible" };
  if (neuron.rewardShareBps === 0) return { kind: "stopped" };
  // At expiresAt itself the share is still 100%; it falls from the next moment.
  if (status.now > expiresAt) {
    return {
      kind: "falling",
      rewardShareBps: neuron.rewardShareBps,
      zeroAt: expiresAt + status.decayPeriodMs,
    };
  }
  if (
    status.confirmationValidUntil !== null &&
    status.confirmationValidUntil > expiresAt
  ) {
    return { kind: "due", deadline: expiresAt };
  }
  return { kind: "confirmed", until: expiresAt };
};

export type ParticipationCardState =
  | { kind: "stopped"; count: number }
  | { kind: "falling"; count: number; zeroAt: number }
  // Enforcement has not started yet.
  | { kind: "upcoming"; enforcementStart: number; validUntil: number }
  // A confirmation runs out soon and confirming now extends it.
  | { kind: "open"; deadline: number; validUntil: number }
  | { kind: "confirmed"; until: number };

// Returns what the card above the neuron list shows, or null to show nothing:
// while the canister has no enforcement start, or the user has no neurons that
// meet the conditions for rewards.
export const participationCardState = (
  status: ParticipationStatus | undefined
): ParticipationCardState | null => {
  if (!status || status.enforcementStart === null) return null;
  const states = status.neurons
    .map((neuron) => neuronParticipationState(neuron, status))
    .filter(
      (state): state is NeuronParticipationState =>
        state !== null && state.kind !== "ineligible"
    );
  if (!states.length) return null;

  const stopped = states.filter((state) => state.kind === "stopped");
  if (stopped.length) return { kind: "stopped", count: stopped.length };

  const falling = states.flatMap((state) =>
    state.kind === "falling" ? [state] : []
  );
  if (falling.length) {
    return {
      kind: "falling",
      count: falling.length,
      zeroAt: Math.min(...falling.map((state) => state.zeroAt)),
    };
  }

  const due = states.flatMap((state) => (state.kind === "due" ? [state] : []));
  if (due.length && status.confirmationValidUntil !== null) {
    if (status.now < status.enforcementStart) {
      return {
        kind: "upcoming",
        enforcementStart: status.enforcementStart,
        validUntil: status.confirmationValidUntil,
      };
    }
    return {
      kind: "open",
      deadline: Math.min(...due.map((state) => state.deadline)),
      validUntil: status.confirmationValidUntil,
    };
  }

  const confirmed = states.flatMap((state) =>
    state.kind === "confirmed" ? [state] : []
  );
  return {
    kind: "confirmed",
    until: Math.min(...confirmed.map((state) => state.until)),
  };
};

const dayFormat = new Intl.DateTimeFormat("en-GB", {
  day: "numeric",
  month: "long",
  year: "numeric",
  timeZone: "UTC",
});

// Dates in the canister are exclusive ends (the first millisecond after), so the
// last day covered is the day before.
export const formatLastDay = (end: number): string =>
  dayFormat.format(new Date(end - 1));

export const formatDay = (ts: number): string => dayFormat.format(new Date(ts));

// Rounds down to one decimal, so a falling share never reads 100%.
export const formatShare = (bps: number): string =>
  `${Math.floor(bps / 10) / 10}%`;

export const countNeurons = (count: number): string =>
  `${count} ${count === 1 ? "neuron" : "neurons"}`;
