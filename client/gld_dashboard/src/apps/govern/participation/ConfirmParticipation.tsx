import { ReactNode } from "react";
import BtnPrimary from "@shared/ui/button/HorizontalButton";
import MutationStatusIcon from "@shared/components/MutationStatusIcon";
import { ConfirmParticipationFailure } from "@services/sns_rewards/participation";
import useConfirmParticipation from "./useConfirmParticipation";
import { countNeurons, formatLastDay } from "./status";

const STATEMENT = "I vote myself, or I chose the neuron I follow.";

// The outlined button uses the primary color, which is dark grey in the dark theme.
const OUTLINED_DARK = "dark:border-content/40 dark:text-content";

const failureText = (failure: ConfirmParticipationFailure): string => {
  switch (failure.kind) {
    case "NoNeurons":
      return "This principal is not a hotkey of any GOLDAO neuron. Add it to your neurons first, then confirm.";
    case "RateLimited":
      return `You confirmed a few minutes ago. You can confirm again after ${new Date(
        failure.retryAt
      ).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}.`;
    case "AlreadyInProgress":
      return "A confirmation for this principal is still running. Wait a moment and check the status again.";
    case "NotActive":
      return "Confirmations are not open yet.";
    case "AnonymousCaller":
      return "Connect your wallet to confirm.";
    case "InternalError":
      return `The confirmation failed: ${failure.message}. Please retry later.`;
  }
};

const Result = ({
  status,
  children,
  actions,
}: {
  status: "pending" | "success" | "error";
  children: ReactNode;
  actions?: ReactNode;
}) => (
  <div className="flex flex-col items-center gap-6 py-4 text-center">
    <MutationStatusIcon status={status} size="md" />
    <div>{children}</div>
    {actions && <div className="flex gap-4">{actions}</div>}
  </div>
);

const ConfirmParticipation = ({
  validUntil,
  onClose,
  onAddNeuron,
}: {
  // Until when a confirmation made now is valid.
  validUntil: number;
  onClose: () => void;
  onAddNeuron: () => void;
}) => {
  const confirm = useConfirmParticipation();

  const close = () => {
    confirm.reset();
    onClose();
  };
  const addNeuron = () => {
    close();
    onAddNeuron();
  };
  const closeButton = (
    <BtnPrimary
      shape="round"
      variant="outlined"
      className={OUTLINED_DARK}
      onClick={close}
    >
      Close
    </BtnPrimary>
  );

  if (confirm.isPending) {
    return <Result status="pending">Confirming your neurons...</Result>;
  }

  if (confirm.isError) {
    return (
      <Result status="error" actions={closeButton}>
        The confirmation failed. Please retry later.
      </Result>
    );
  }

  if (confirm.isSuccess) {
    const outcome = confirm.data;
    if (outcome.ok) {
      return (
        <Result status="success" actions={closeButton}>
          {countNeurons(outcome.neuronIds.length)} confirmed until{" "}
          {formatLastDay(outcome.confirmedUntil)}. The change shows in your
          rewards from the next daily update.
        </Result>
      );
    }
    return (
      <Result
        status="error"
        actions={
          <>
            {closeButton}
            {outcome.failure.kind === "NoNeurons" && (
              <BtnPrimary shape="round" onClick={addNeuron}>
                Add neuron
              </BtnPrimary>
            )}
          </>
        }
      >
        {failureText(outcome.failure)}
      </Result>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      <div>
        By confirming, you state for every GOLDAO neuron that this principal
        is a hotkey of:
      </div>
      <div className="border border-border bg-surface-secondary rounded-xl p-4 font-semibold text-center">
        "{STATEMENT}"
      </div>
      <div className="text-sm text-content/60">
        Your neurons stay confirmed until {formatLastDay(validUntil)}. A neuron
        that is not listed under My GOLDAO neurons is not covered.{" "}
        <button
          type="button"
          className="underline cursor-pointer"
          onClick={addNeuron}
        >
          Add it first
        </button>
        , then confirm.
      </div>
      <div className="flex justify-end gap-4 mt-2">
        <BtnPrimary
          shape="round"
          variant="outlined"
          className={OUTLINED_DARK}
          onClick={close}
        >
          Cancel
        </BtnPrimary>
        <BtnPrimary shape="round" onClick={() => confirm.mutate()}>
          Confirm
        </BtnPrimary>
      </div>
    </div>
  );
};

export default ConfirmParticipation;
