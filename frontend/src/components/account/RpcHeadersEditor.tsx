import type { RpcHeaderInput } from '../../api/account';
import { Button, Input } from '../ui';

export interface HeaderRow {
  name: string;
  value: string;
  kept: boolean;
}

export function rowsOf(names: string[]): HeaderRow[] {
  return names.map((name) => ({ name, value: '', kept: true }));
}

export function inputsOf(rows: HeaderRow[]): RpcHeaderInput[] {
  return rows
    .filter((row) => row.name.trim())
    .map((row) => ({ name: row.name.trim(), value: row.value.trim() ? row.value : undefined }));
}

interface Props {
  rows: HeaderRow[];
  onChange: (rows: HeaderRow[]) => void;
}

export function RpcHeadersEditor({ rows, onChange }: Props) {
  const patch = (index: number, change: Partial<HeaderRow>) =>
    onChange(rows.map((row, at) => (at === index ? { ...row, ...change } : row)));

  return (
    <div className="grid gap-1.5">
      {rows.map((row, index) => (
        <div key={index} className="flex items-center gap-1.5">
          <Input
            className="w-[34%] font-mono-ui"
            placeholder="Header name"
            value={row.name}
            spellCheck={false}
            autoComplete="off"
            aria-label="Header name"
            onChange={(event) => patch(index, { name: event.target.value, kept: false })}
          />
          <Input
            className="min-w-0 flex-1 font-mono-ui"
            type="password"
            placeholder={row.kept ? 'Saved, leave empty to keep' : 'Value'}
            value={row.value}
            spellCheck={false}
            autoComplete="new-password"
            aria-label="Header value"
            onChange={(event) => patch(index, { value: event.target.value })}
          />
          <Button
            variant="ghost"
            className="h-6 px-2 text-xs"
            aria-label="Remove header"
            onClick={() => onChange(rows.filter((_, at) => at !== index))}
          >
            ✕
          </Button>
        </div>
      ))}
      <div>
        <Button variant="ghost" className="h-6 px-2 text-xs" onClick={() => onChange([...rows, { name: '', value: '', kept: false }])}>
          + Add header
        </Button>
      </div>
    </div>
  );
}
