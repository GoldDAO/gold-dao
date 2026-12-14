import Link from 'next/link'
import DocsPage from '@/components/docs/DocsPage'
import { Ext, Note, Table } from '@/components/docs/elements'
import { canisters } from '@/docs/canisters'
import { docsMetadata } from '@/docs/metadata'
import { docsPath } from '@/docs/nav'
import { canisterUrl, links, proposalUrl } from '@/links'

export const metadata = docsMetadata('confirm-participation')

export default function Page () {
  return (
    <DocsPage
      slug='confirm-participation'
      lead='From 1 February 2027 a GOLDAO neuron receives its full rewards only while its owner confirms once a quarter that they take part in governance. The confirmation is one click in the Gold DAO app.'
    >
      <h2>What you confirm</h2>
      <p>
        <Ext href={proposalUrl(428)}>Proposal 428</Ext> made a quarterly
        confirmation a condition for rewards. By confirming, you state for
        your neurons:
      </p>
      <blockquote>I vote myself, or I chose the neuron I follow.</blockquote>
      <p>
        The confirmation changes nothing in the SNS itself. Your neurons vote
        and follow as before. It only decides whether they keep their share of
        the rewards paid by Gold DAO, see{' '}
        <Link href={docsPath('rewards')}>Rewards</Link>.
      </p>

      <h2>Confirm</h2>
      <ol>
        <li>
          Open the <Ext href={links.appGovern}>Gold DAO app</Ext> and sign in.
          Your neurons have to be listed under{' '}
          <strong>My GOLDAO neurons</strong>. If they are not, add them with a
          hotkey as described in{' '}
          <Link href={docsPath('claim-rewards')}>Claim rewards</Link>.
        </li>
        <li>
          The box above the list shows the state of your neurons. Click{' '}
          <strong>Confirm participation</strong>.
        </li>
        <li>
          Read the statement and click <strong>Confirm</strong>.
        </li>
      </ol>
      <p>
        One confirmation covers every GOLDAO neuron on which your principal
        was a hotkey at the last daily update, at 09:00 UTC. A neuron you add
        later, a new neuron and a neuron split off another one need a
        confirmation of their own, which you can make from the next daily
        update on. The{' '}
        <strong>Participation</strong> column of the list shows the state of
        each neuron.
      </p>

      <h2>How long a confirmation lasts</h2>
      <p>
        Confirmations follow the calendar quarters in UTC. A confirmation is
        valid until the end of the quarter in which it is made. In the last 14
        days of a quarter it is valid until the end of the next quarter, so the
        app asks you to confirm from mid-March, mid-June, mid-September and
        mid-December. Confirmations made before 1 April 2027 last until 30 June
        2027, so nobody has to confirm twice at the start.
      </p>
      <Table>
        <thead>
          <tr>
            <th scope='col'>Confirmed</th>
            <th scope='col'>Valid until</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <td>Up to 16 June 2027</td>
            <td>30 June 2027</td>
          </tr>
          <tr>
            <td>17 June to 16 September 2027</td>
            <td>30 September 2027</td>
          </tr>
          <tr>
            <td>17 September to 17 December 2027</td>
            <td>31 December 2027</td>
          </tr>
          <tr>
            <td>18 December 2027 to 17 March 2028</td>
            <td>31 March 2028</td>
          </tr>
        </tbody>
      </Table>
      <p>
        Confirming again before the last 14 days of a quarter does not hurt,
        but it does not extend anything either.
      </p>

      <h2>Without a confirmation</h2>
      <p>
        When a confirmation runs out, or on 1 February 2027 for a neuron that was
        never confirmed, the rewards of the neuron fall in a straight line over
        28 days. After 14 days it receives half of its usual share, after 28
        days nothing.
      </p>
      <ul>
        <li>
          The share a neuron loses goes to the confirmed neurons. It is not
          paid back later.
        </li>
        <li>
          The share is applied once a day, at the daily update at 09:00 UTC, to
          the maturity the neuron gained since the update before. A late
          confirmation therefore restores the full share at the next daily
          update, for the whole day before it.
        </li>
        <li>
          Rewards that were already assigned to a neuron stay claimable.
        </li>
      </ul>
      <Note>
        The app shows <strong>Rewards are falling</strong> while the share of
        a neuron goes down, and <strong>earns no rewards</strong> once it is
        zero. Both go away with a confirmation.
      </Note>

      <h2>Neurons owned by a canister</h2>
      <p>
        A canister that controls GOLDAO neurons, or is a hotkey of them,
        confirms by calling <code>confirm_participation</code> on the{' '}
        <Ext href={canisterUrl(canisters.snsRewards)}>rewards canister</Ext>.
        The method takes no argument and confirms every neuron on which the
        calling principal had a permission at the last daily update (09:00
        UTC). A principal can confirm once every
        10 minutes, and calls from the anonymous principal are refused.{' '}
        <code>get_participation_status</code> returns the state of up to 500
        neurons.
      </p>
    </DocsPage>
  )
}
