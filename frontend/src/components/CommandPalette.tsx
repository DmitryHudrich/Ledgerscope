import { useEffect, useMemo, useRef, useState } from 'react';

import { Kbd, Panel, cx } from './ui';

export interface Command {
  id: string;
  title: string;
  group: string;
  keys?: string;
  run: () => void;
}

interface Props {
  commands: Command[];
  onClose: () => void;
}

function score(query: string, text: string): number | null {
  const haystack = text.toLowerCase();
  const direct = haystack.indexOf(query);
  if (direct >= 0) return direct === 0 ? 0 : 1 + direct / 100;
  let position = 0;
  let gaps = 0;
  for (const char of query) {
    const found = haystack.indexOf(char, position);
    if (found < 0) return null;
    gaps += found - position;
    position = found + 1;
  }
  return 10 + gaps / 100;
}

export function CommandPalette({ commands, onClose }: Props) {
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const list = useRef<HTMLUListElement>(null);

  const results = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle) return commands;
    return commands
      .map((command) => ({ command, rank: score(needle, `${command.group} ${command.title}`) }))
      .filter((entry): entry is { command: Command; rank: number } => entry.rank !== null)
      .sort((a, b) => a.rank - b.rank)
      .map((entry) => entry.command);
  }, [commands, query]);

  useEffect(() => {
    setActive(0);
  }, [query]);

  useEffect(() => {
    list.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [active, results]);

  const execute = (command: Command | undefined) => {
    if (!command) return;
    onClose();
    command.run();
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onClose();
    } else if (event.key === 'ArrowDown') {
      event.preventDefault();
      setActive((index) => (results.length ? (index + 1) % results.length : 0));
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setActive((index) => (results.length ? (index - 1 + results.length) % results.length : 0));
    } else if (event.key === 'Enter') {
      event.preventDefault();
      execute(results[active]);
    }
  };

  return (
    <div
      className="fixed inset-0 z-[60] flex items-start justify-center bg-[color-mix(in_srgb,var(--plane)_60%,transparent)] px-4 pt-[14vh] backdrop-blur-[2px]"
      onPointerDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
      onKeyDown={onKeyDown}
    >
      <Panel className="flex max-h-[60vh] w-full max-w-[560px] flex-col overflow-hidden bg-surface-1 shadow-pop" role="dialog" aria-modal="true" aria-label="Command palette">
        <input
          autoFocus
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder="Type a command…"
          role="combobox"
          aria-expanded="true"
          aria-controls="command-palette-list"
          aria-activedescendant={results[active] ? `cmd-${results[active].id}` : undefined}
          className="w-full border-0 border-b border-hairline bg-transparent px-4 py-3 text-sm text-text-primary outline-none placeholder:text-text-muted"
        />
        <ul id="command-palette-list" ref={list} role="listbox" className="m-0 min-h-0 flex-1 list-none overflow-y-auto p-1.5">
          {results.length === 0 && <li className="px-3 py-6 text-center text-xs text-text-muted">No matching commands</li>}
          {results.map((command, index) => (
            <li
              key={command.id}
              id={`cmd-${command.id}`}
              role="option"
              aria-selected={index === active}
              className={cx(
                'flex cursor-pointer items-center gap-3 rounded-ui-sm px-3 py-2 text-[13px]',
                index === active ? 'bg-surface-2 text-text-primary' : 'text-text-secondary',
              )}
              onPointerMove={() => setActive(index)}
              onClick={() => execute(command)}
            >
              <span className="w-[72px] shrink-0 text-[10px] font-semibold uppercase tracking-[0.08em] text-text-muted">{command.group}</span>
              <span className="min-w-0 flex-1 truncate">{command.title}</span>
              {command.keys && <Kbd>{command.keys}</Kbd>}
            </li>
          ))}
        </ul>
      </Panel>
    </div>
  );
}
