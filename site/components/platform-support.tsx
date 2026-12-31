// A test in the desktop crate and one in the UI compare this file with the app.
import rows from '../../rust/apps/desktop/platform-support.json';

const SYSTEMS = ['mac', 'win', 'linux'] as const;

/** Which feature works on which system, with the reason for every no. */
export function PlatformSupport() {
  return (
    <table>
      <thead>
        <tr>
          <th>Feature</th>
          <th>macOS</th>
          <th>Windows</th>
          <th>Linux</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr key={row.id}>
            <td>{row.feature}</td>
            {SYSTEMS.map((system) => (
              <td key={system}>{row[system] === true ? 'Yes' : `No. ${row[system]}`}</td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}
