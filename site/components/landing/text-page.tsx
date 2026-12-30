import Link from 'next/link';
import { SITE_NAME } from '@/lib/site';
import { Footer } from './footer';

/** A plain page of text in the look of the landing page, such as the privacy policy. */
export function TextPage({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="landing">
      <main className="wrap text-page">
        <Link className="home" href="/">
          ← {SITE_NAME}
        </Link>
        <h1>{title}</h1>
        {children}
      </main>
      <Footer />
    </div>
  );
}
