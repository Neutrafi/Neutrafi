import Link from 'next/link';
import { GITHUB_URL, SPONSORS_URL } from '@/lib/site';

export function Footer() {
  return (
    <footer>
      <div className="wrap">
        <p>
          © 2026 Neutrafi contributors · AGPL-3.0-only · The phone companion and{' '}
          <span className="mono">nf-remote-proto</span> are MIT OR Apache-2.0.
        </p>
        <nav aria-label="Footer">
          <Link href="/docs/guide/">Docs</Link>
          <Link href="/privacy/">Privacy</Link>
          <Link href="/support/">Support</Link>
          <a href={GITHUB_URL}>GitHub</a>
          <a href={SPONSORS_URL} target="_blank" rel="noreferrer noopener">
            Sponsor
          </a>
          <a href={`${GITHUB_URL}/blob/main/SECURITY.md`}>Security</a>
          <a href={`${GITHUB_URL}/blob/main/CONTRIBUTING.md`}>Contributing</a>
        </nav>
      </div>
    </footer>
  );
}
