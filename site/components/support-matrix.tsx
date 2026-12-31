import { GITHUB_URL } from '@/lib/site';
// The app's words come from the same file, so the two cannot differ.
import rows from '../../rust/crates/nf-devices/supported-interfaces.json';

const WORDS: Record<string, string> = {
  tested: 'Tested',
  reported: 'Reported',
  codeOnly: 'Not tested',
  notPossible: 'Not possible',
};

/** The interfaces Neutrafi drives on one system, one row per function. */
export function SupportMatrix({ system }: { system: 'linux' | 'macos' | 'windows' }) {
  return (
    <table>
      <thead>
        <tr>
          <th>Device</th>
          <th>Function</th>
          <th>State</th>
          <th>Evidence</th>
        </tr>
      </thead>
      <tbody>
        {rows
          .filter((row) => row.system === system)
          .map((row) => (
            <tr key={`${row.device} ${row.function}`}>
              <td>{row.device}</td>
              <td>
                {row.function}
                {'note' in row && row.note ? <div>{row.note}</div> : null}
              </td>
              <td>{WORDS[row.state]}</td>
              <td>
                <a
                  href={
                    row.evidence.startsWith('http')
                      ? row.evidence
                      : `${GITHUB_URL}/blob/main/${row.evidence}`
                  }
                >
                  Source
                </a>
              </td>
            </tr>
          ))}
      </tbody>
    </table>
  );
}
