import clsx from "clsx";
import { ParticipationStatus } from "@services/sns_rewards/participation";
import {
  neuronParticipationState,
  formatDay,
  formatLastDay,
  formatShare,
} from "./status";

// Participation of one neuron in the neuron list; empty when the status is unknown.
const BadgeParticipation = ({
  neuronId,
  status,
}: {
  neuronId: string;
  status: ParticipationStatus;
}) => {
  const neuron = status.neurons.find((n) => n.neuronId === neuronId);
  const state = neuron ? neuronParticipationState(neuron, status) : null;
  if (!state) return <div>-</div>;

  const badge = (() => {
    switch (state.kind) {
      case "confirmed":
        return {
          label: "Confirmed",
          title: `Confirmed until ${formatLastDay(state.until)}`,
          className: "bg-success/15",
        };
      case "due":
        return {
          label: "Confirmation due",
          title: `Confirm by ${formatLastDay(state.deadline)} to keep full rewards`,
          className: "bg-warning/15",
        };
      case "falling":
        return {
          label: `Rewards at ${formatShare(state.rewardShareBps)}`,
          title: `Not confirmed. Rewards reach zero on ${formatDay(state.zeroAt)}`,
          className: "bg-warning/15",
        };
      case "stopped":
        return {
          label: "No rewards",
          title: "Not confirmed in time",
          className: "bg-danger/15",
        };
      case "ineligible":
        return {
          label: "Not eligible",
          title:
            "Earns no rewards: the dissolve delay is below two years or the neuron is dissolving. New neurons count from the next daily update at 09:00 UTC.",
          className: "bg-surface-secondary",
        };
    }
  })();

  return (
    <div
      title={badge.title}
      className={clsx(
        "rounded-full px-4 py-2 flex items-center justify-center",
        badge.className
      )}
    >
      <div className="text-xs font-semibold shrink-0">{badge.label}</div>
    </div>
  );
};

export default BadgeParticipation;
