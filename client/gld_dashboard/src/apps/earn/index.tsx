import clsx from "clsx";
import { GLDT_STAKE_CANISTER_ID } from "@constants";
import { useAuth } from "@auth/index";
import InnerAppLayout from "@shared/components/app-layout/inner-app";
import GradientCard from "@shared/ui/card/GradientCard";
import useFetchUserPosition from "@earn/hooks/useFetchUserPosition";
import NumberToLocaleString from "@shared/components/numbers/NumberToLocaleString";

const styles = {
  container: clsx("border border-border bg-surface-primary rounded-xl"),
  title: clsx("text-content text-center xl:text-left"),
  totalAmount: clsx("font-semibold text-xl"),
  description: clsx("text-sm text-content/60"),
};

// GLDT staking closed with gldt_stake 1.1.0: the canister paid every position out to
// its owner and refuses every staking action. A connected user who still shows an
// amount has a payout that is not final yet (one waiting for a retry, for example).
const Earn = () => {
  const { isConnected, unauthenticatedAgent, principalId } = useAuth();

  const position = useFetchUserPosition(GLDT_STAKE_CANISTER_ID, {
    enabled: isConnected && !!unauthenticatedAgent && !!principalId,
    agent: unauthenticatedAgent,
    owner: principalId,
  });

  const gldtStillOwed = position.isSuccess
    ? position.data.staked_amount + position.data.total_withdrawable_amount
    : 0;
  const goldaoStillOwed = position.isSuccess
    ? position.data.total_rewards_amount
    : 0;

  return (
    <InnerAppLayout>
      <InnerAppLayout.LeftPanel>
        <div className="text-4xl xl:text-6xl flex flex-col justify-center items-center xl:items-start">
          <div className="font-semibold text-gold/90">GLDT staking</div>
          <div className="font-light">has closed</div>
        </div>
        <div className="flex flex-col items-center xl:items-start text-content/60 my-3">
          <div className="text-center xl:text-left">
            Every position was paid out to its owner. There is nothing left to
            claim or withdraw.
          </div>
        </div>
      </InnerAppLayout.LeftPanel>
      <InnerAppLayout.RightPanel>
        <div>
          <GradientCard
            className={clsx(
              "px-4 xl:px-8 pt-4 xl:pt-8 pb-8 xl:pb-12",
              "rounded-tr-[inherit]"
            )}
          >
            <div className="text-xl font-semibold mb-4">
              Where the staked GLDT went
            </div>
            <div className="flex flex-col gap-3 text-content/80">
              <p>
                Gold DAO closed GLDT staking with an upgrade of the staking
                canister. The canister then sent every position to the account
                of its owner: the staked GLDT, including amounts that were still
                dissolving or had dissolved without being withdrawn, and the
                rewards that could be claimed. Each payout is less the ledger
                fee.
              </p>
              <p>
                The tokens are in the wallet of the principal that staked them.
                Staking, claiming and withdrawing are no longer possible.
              </p>
            </div>
          </GradientCard>

          {(gldtStillOwed > 0 || goldaoStillOwed > 0) && (
            <div className="pt-8 px-4 pb-4 xl:px-8 xl:pb-8">
              <div className={styles.container}>
                <div className="rounded-[inherit] p-4">
                  <div className={styles.title}>
                    Still on its way to your account
                  </div>
                  <div className="flex flex-col items-center xl:items-start mt-2 gap-1">
                    {gldtStillOwed > 0 && (
                      <div className={styles.totalAmount}>
                        <NumberToLocaleString
                          value={gldtStillOwed}
                          decimals={5}
                        />{" "}
                        <span className="text-content/60 font-normal">GLDT</span>
                      </div>
                    )}
                    {goldaoStillOwed > 0 && (
                      <div className={styles.totalAmount}>
                        <NumberToLocaleString
                          value={goldaoStillOwed}
                          decimals={5}
                        />{" "}
                        <span className="text-content/60 font-normal">
                          GOLDAO
                        </span>
                      </div>
                    )}
                    <div className={styles.description}>
                      This payout is not final yet. It reaches your account
                      without anything to do on your side.
                    </div>
                  </div>
                </div>
              </div>
            </div>
          )}
        </div>
      </InnerAppLayout.RightPanel>
    </InnerAppLayout>
  );
};

export default Earn;
