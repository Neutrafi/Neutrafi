import type { Metadata } from 'next';
import Link from 'next/link';
import { TextPage } from '@/components/landing/text-page';
import { GITHUB_URL, SUPPORT_EMAIL } from '@/lib/site';
import '../landing.css';

export const metadata: Metadata = {
  title: 'Support',
  description: 'Get help with Neutrafi and the phone app Neutrafi Remote.',
  alternates: { canonical: '/support/' },
};

export default function Support() {
  return (
    <TextPage title="Support">
      <p>
        Write to <a href={`mailto:${SUPPORT_EMAIL}`}>{SUPPORT_EMAIL}</a> for help with Neutrafi or the
        phone app Neutrafi Remote. An answer can take some days.
      </p>

      <h2>The phone does not find the computer</h2>
      <ul>
        <li>Neutrafi must run on the computer, with Remote switched on in Settings.</li>
        <li>The phone and the computer must be on the same network. Guest networks often block this.</li>
        <li>On an iPhone or iPad, allow Local Network for Neutrafi Remote in the Settings app.</li>
        <li>On Windows, allow Neutrafi on private networks when the firewall asks.</li>
      </ul>
      <p>
        <Link href="/docs/guide/phone/">The phone guide</Link> shows pairing step by step.
      </p>

      <h2>Everything else</h2>
      <ul>
        <li>
          <Link href="/docs/guide/troubleshooting/">Troubleshooting</Link> covers sound, devices and
          measurements.
        </li>
        <li>
          <a href={`${GITHUB_URL}/discussions`}>GitHub Discussions</a> is for questions and ideas.
        </li>
        <li>
          <a href={`${GITHUB_URL}/issues/new/choose`}>GitHub Issues</a> is for bugs. Attach the report
          from Settings › Diagnostics › Export report.
        </li>
        <li>
          Report a security problem in private, as{' '}
          <a href={`${GITHUB_URL}/blob/main/SECURITY.md`}>the security policy</a> describes.
        </li>
      </ul>
    </TextPage>
  );
}
