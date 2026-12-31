import type { Metadata } from 'next';
import Link from 'next/link';
import { TextPage } from '@/components/landing/text-page';
import { SUPPORT_EMAIL } from '@/lib/site';
import '../landing.css';

export const metadata: Metadata = {
  title: 'Privacy policy',
  description:
    'What the Neutrafi desktop app, the Neutrafi Remote phone app and neutrafi.com do with your data.',
  alternates: { canonical: '/privacy/' },
};

export default function PrivacyPolicy() {
  return (
    <TextPage title="Privacy policy">
      <p>
        Last changed on 31 December 2026. This policy covers the Neutrafi desktop app and plugin, the
        phone app Neutrafi Remote, and this website. Neutrafi is free, open-source software published
        by Akshay Kalathil.
      </p>
      <p>
        <strong>
          In short: we collect nothing through the apps. They need no account and have no
          advertising, no analytics and no crash uploader. Your sound and your measurements stay on
          your own devices, unless you turn on sync to a server that you or somebody you trust runs.
        </strong>
      </p>

      <h2>Neutrafi Remote, the phone app</h2>
      <p>
        The phone app connects directly to your own computer, on your local network or on your
        Tailscale network if you use one. The connection is encrypted, and the app accepts only the
        certificate of the computer you paired. Nothing goes to us or to anybody else. The phone app
        has no account and no sync.
      </p>
      <ul>
        <li>
          <strong>Camera.</strong> Used only while you scan the pairing code. The picture is read on
          the phone. It is not saved and not sent.
        </li>
        <li>
          <strong>Microphone.</strong> Used only while you measure a room, after you agree. The
          recording of the test sound goes from the phone to your computer. The phone does not save
          it.
        </li>
        <li>
          <strong>Local network.</strong> Used to find your computer and to talk to it.
        </li>
        <li>
          <strong>Sent to your computer.</strong> The model name of the phone, so that you recognise
          it in the list of paired phones, and the changes you make, such as the volume.
        </li>
        <li>
          <strong>Kept on the phone.</strong> The pairing with your computer, in the secure storage of
          the phone, and your choice of colour. Also an event log of at most seven days and 1 MB, with
          pairing, connection, measurement steps and errors, but no sound, addresses or codes. It
          leaves the phone when you share it or send it to your computer yourself. The backup of your
          phone may include it.
        </li>
      </ul>

      <h2>The desktop app and the plugin</h2>
      <ul>
        <li>
          <strong>Sound.</strong> What your computer plays is processed in memory. It is not recorded
          and not uploaded.
        </li>
        <li>
          <strong>Room measurements.</strong> The result of each measured spot is saved on your
          computer. Unused ones are deleted after 30 days. The raw microphone recording is not kept.
        </li>
        <li>
          <strong>Sync.</strong> Off until you sign in to a sync server. You or somebody you trust
          runs that server, and we run none. The app then sends your profiles with their targets and
          measured curves, your EQs and microphone files, the name, system and app version of each
          computer, the names of its outputs with the sound each one uses, and, if you want, app
          settings. It sends no music and no room recordings. Your computer encrypts all of this
          first, with a key that the server never gets.
        </li>
        <li>
          <strong>What a sync server can see.</strong> The name of your account, with a hash of its
          password or your identifier at the provider that you sign in with. How many computers are
          signed in, when each signed in and was last seen, and their network addresses while they
          are connected. How many documents there are, how large each is and when it was saved. It
          can also refuse, hold back or delete them. A provider such as Google handles its sign-in
          under its own privacy policy.
        </li>
        <li>
          <strong>Headphone search.</strong> The app downloads the headphone list of OPRA by Roon from{' '}
          <span className="mono">opra.roonlabs.net</span>, at most once every seven days. You can
          switch this off in Settings › Privacy.
        </li>
        <li>
          <strong>Updates.</strong> The app asks GitHub once a day if there is a new version.
          You can switch this off in Settings › General.
        </li>
        <li>
          <strong>Reports.</strong> Logs and crash reports stay on your computer. You can save them as
          a file and attach it to a bug report yourself.
        </li>
      </ul>
      <p>
        With these two downloads, Roon Labs and GitHub see your IP address and the time, as with every
        web request. These requests carry no name, no identifier and nothing about your sound.{' '}
        <Link href="/docs/guide/privacy/">The guide</Link> lists every permission and every file.
      </p>

      <h2>This website</h2>
      <p>
        neutrafi.com is hosted by Cloudflare, which processes your IP address to deliver the pages. We
        count page views and load times with{' '}
        <a href="https://www.cloudflare.com/web-analytics/">Cloudflare Web Analytics</a>. Cloudflare
        says that it sets no cookies and does not fingerprint visitors. The apps do not use it.
      </p>

      <h2>App stores and GitHub</h2>
      <p>
        If you install Neutrafi Remote from the App Store or Google Play, Apple or Google handles the
        download under its own privacy policy. Both show us totals, such as the number of
        installations, and crash reports from people who agreed to share them with developers. If you
        write to us on GitHub, your message is public and GitHub&apos;s privacy policy applies.
      </p>

      <h2>When you write to us</h2>
      <p>
        If you send an email, we use your address and your message only to answer you, and delete them
        when you ask.
      </p>

      <h2>Delete your data</h2>
      <p>
        We hold no data from the apps, so there is nothing to request from us. On the phone, press
        Forget in Settings before you delete the app, because an iPhone can keep the pairing after the
        app is gone. On the computer, Settings › Privacy clears the measurements, and{' '}
        <Link href="/docs/guide/install/#remove">the install guide</Link> shows how to remove
        everything. If you use sync, press Delete… next to Delete account in Settings › Sync, which
        removes your account and its data from the server. Its owner may still have older copies of
        the server, so ask them about those. You can take back the camera, microphone and local
        network permissions in the settings of your device at any time.
      </p>

      <h2>Children</h2>
      <p>The apps are for everyone and collect no data from anyone, including children.</p>

      <h2>Changes and contact</h2>
      <p>
        When this policy changes, the new text and date appear here, and{' '}
        <a href="https://github.com/Neutrafi/Neutrafi/commits/main/site/app/(home)/privacy/page.tsx">
          its history is public
        </a>
        . Questions: <a href={`mailto:${SUPPORT_EMAIL}`}>{SUPPORT_EMAIL}</a>.
      </p>
    </TextPage>
  );
}
