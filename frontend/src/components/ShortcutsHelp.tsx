import { HOTKEYS } from '../lib/hotkeys';
import { SELECTION_SHORTCUTS } from '../lib/selection';
import { IconClose } from './Icons';
import { Button, Kbd, Panel } from './ui';

const SHARED = new Set(['Ctrl+F', '?']);

interface Row {
  keys: string;
  action: string;
}

function sections(): Array<[string, Row[]]> {
  const map = new Map<string, Row[]>();
  for (const hotkey of HOTKEYS) {
    const rows = map.get(hotkey.group) ?? [];
    rows.push({ keys: hotkey.combo, action: hotkey.title });
    map.set(hotkey.group, rows);
  }
  map.set('Selection', SELECTION_SHORTCUTS.filter((shortcut) => !SHARED.has(shortcut.keys)));
  return [...map.entries()];
}

export function ShortcutsHelp({ onClose }: { onClose: () => void }) {
  return (
    <Panel
      className="absolute right-[calc(var(--inspector-w)+16px)] top-16 z-30 flex max-h-[calc(100%-96px)] w-[360px] flex-col p-3 shadow-pop"
      role="dialog"
      aria-label="Keyboard shortcuts"
    >
      <div className="mb-2 flex flex-none items-center justify-between">
        <h2 className="m-0 text-[11px] font-semibold uppercase tracking-[0.08em] text-text-secondary">Keyboard shortcuts</h2>
        <Button variant="ghost" icon onClick={onClose} aria-label="Close shortcuts">
          <IconClose size={14} />
        </Button>
      </div>
      <div className="grid min-h-0 gap-3 overflow-y-auto overscroll-contain">
        {sections().map(([group, rows]) => (
          <section key={group}>
            <h3 className="m-0 mb-1.5 text-[10px] font-semibold uppercase tracking-[0.08em] text-text-muted">{group}</h3>
            <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1.5 text-xs">
              {rows.map((row) => (
                <div key={`${group}-${row.keys}-${row.action}`} className="contents">
                  <dt className="whitespace-nowrap"><Kbd>{row.keys}</Kbd></dt>
                  <dd className="m-0 text-text-secondary">{row.action}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </Panel>
  );
}
