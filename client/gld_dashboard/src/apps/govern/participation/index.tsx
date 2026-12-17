import { useState } from "react";
import clsx from "clsx";
import { useAuth } from "@auth/index";
import Dialog from "@shared/ui/dialog/Dialog";
import BtnPrimary from "@shared/ui/button/HorizontalButton";
import { ParticipationStatus } from "@services/sns_rewards/participation";
import useUserParticipation from "./useUserParticipation";
import ConfirmParticipation from "./ConfirmParticipation";
import {
  ParticipationCardState,
  participationCardState,
  countNeurons,
  formatDay,
  formatLastDay,
} from "./status";

const WEEK_MS = 7 * 24 * 60 * 60 * 1000;

type Tone = "success" | "warning" | "danger" | "neutral";

const describe = (
  card: ParticipationCardState,
  status: ParticipationStatus
): { tone: Tone; title: string; text: string; canConfirm: boolean } => {
  const decayWeeks = Math.round(status.decayPeriodMs / WEEK_MS);
  switch (card.kind) {
    case "upcoming":
      return {
        tone: "neutral",
        title: `Confirm your participation by ${formatLastDay(
          card.enforcementStart
        )}`,
        text: `From ${formatDay(
          card.enforcementStart
        )}, a GOLDAO neuron earns full rewards only while its owner confirms once a quarter that they vote themselves or chose the neuron they follow. Confirm now and your neurons stay confirmed until ${formatLastDay(
          card.validUntil
        )}.`,
        canConfirm: true,
      };
    case "open":
      return {
        tone: "warning",
        title: `Confirm your participation by ${formatLastDay(card.deadline)}`,
        text: `After that day, the rewards of unconfirmed neurons fall to zero over ${decayWeeks} weeks. Confirm now and your neurons stay confirmed until ${formatLastDay(
          card.validUntil
        )}.`,
        canConfirm: true,
      };
    case "falling":
      return {
        tone: "warning",
        title: `Rewards are falling for ${countNeurons(card.count)}`,
        text: `Without a confirmation they reach zero on ${formatDay(
          card.zeroAt
        )}. Confirm now to earn full rewards again from the next daily update. Rewards lost until then are not paid back.`,
        canConfirm: true,
      };
    case "stopped":
      return {
        tone: "danger",
        title: `${countNeurons(card.count)} ${
          card.count === 1 ? "earns" : "earn"
        } no rewards`,
        text: `${
          card.count === 1 ? "It was" : "They were"
        } not confirmed in time. Confirm now to earn full rewards again from the next daily update.`,
        canConfirm: true,
      };
    case "confirmed":
      return {
        tone: "success",
        title: `Participation confirmed until ${formatLastDay(card.until)}`,
        text: "You can confirm again in the last 2 weeks before that date. New and split neurons, and neurons you add, need their own confirmation, from the daily update at 09:00 UTC after they appear.",
        canConfirm: false,
      };
  }
};

const TONES: Record<Tone, { border: string; background: string; title: string }> =
  {
    success: {
      border: "border-success",
      background: "bg-success/10",
      title: "text-success",
    },
    warning: {
      border: "border-warning",
      background: "bg-warning/10",
      title: "text-warning",
    },
    danger: {
      border: "border-danger",
      background: "bg-danger/10",
      title: "text-danger",
    },
    neutral: {
      border: "border-border",
      background: "bg-surface-secondary/40",
      title: "",
    },
  };

// Confirmation of participation (SNS proposal 428). Shows nothing until the
// rewards canister has an enforcement start, and for users without neurons.
const ParticipationCard = ({ onAddNeuron }: { onAddNeuron: () => void }) => {
  const { isConnected } = useAuth();
  const participation = useUserParticipation();
  const [openConfirm, setOpenConfirm] = useState(false);

  const status = participation.data;
  const card = participationCardState(status);
  if (!isConnected || !status || !card) return null;

  const { tone, title, text, canConfirm } = describe(card, status);
  const colors = TONES[tone];

  return (
    <div
      className={clsx(
        "border bg-surface-primary rounded-xl mb-4 xl:mb-8",
        colors.border
      )}
    >
      <div
        className={clsx(
          "rounded-[inherit] p-4 flex flex-col xl:flex-row xl:items-center justify-between gap-4",
          colors.background
        )}
      >
        <div>
          <div className={clsx("font-semibold", colors.title)}>{title}</div>
          <div className="text-sm text-content/60 mt-1">{text}</div>
        </div>
        {canConfirm && status.confirmationValidUntil !== null && (
          <BtnPrimary
            shape="round"
            className="shrink-0"
            onClick={() => setOpenConfirm(true)}
          >
            Confirm participation
          </BtnPrimary>
        )}
      </div>

      {status.confirmationValidUntil !== null && (
        <Dialog
          open={openConfirm}
          handleOnClose={() => setOpenConfirm(false)}
          title="Confirm participation"
          size="md"
        >
          <ConfirmParticipation
            validUntil={status.confirmationValidUntil}
            onClose={() => setOpenConfirm(false)}
            onAddNeuron={onAddNeuron}
          />
        </Dialog>
      )}
    </div>
  );
};

export default ParticipationCard;
