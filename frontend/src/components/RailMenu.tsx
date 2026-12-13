import { useState, type ReactNode } from 'react';

import { Kbd, Panel, cx, focusRing } from './ui';

export interface RailItem {
  id: string;
  label: string;
  icon: ReactNode;
  onClick: () => void;
  active?: boolean;
  disabled?: boolean;
  keys?: string;
  hint?: string;
  badge?: number;
  danger?: boolean;
}

export type RailEntry = RailItem | 'separator';

export interface RailGroup {
  id: string;
  label: string;
  icon: ReactNode;
  header?: ReactNode;
  badge?: number;
  dot?: string;
  active?: boolean;
  items: RailEntry[];
}

export function RailMenu({ groups }: { groups: RailGroup[] }) {
  const [closed, setClosed] = useState<string | null>(null);
  const [anchor, setAnchor] = useState({ left: 0, top: 0, pad: 4 });

  const measure = (element: HTMLElement) => {
    const header = element.closest('header');
    const box = element.getBoundingClientRect();
    const edge = header ? header.getBoundingClientRect().bottom : box.bottom + 4;
    setAnchor({ left: Math.round(box.left), top: Math.round(box.bottom), pad: Math.max(0, Math.round(edge - box.bottom)) });
  };

  return (
    <nav className="flex items-center gap-0.5" aria-label="Tools">
      <>
        {groups.map((group) => (
          <div
            key={group.id}
            className="group relative"
            data-closed={closed === group.id ? '' : undefined}
            onPointerEnter={(event) => measure(event.currentTarget)}
            onFocus={(event) => measure(event.currentTarget)}
            onPointerLeave={() => setClosed((current) => (current === group.id ? null : current))}
          >
            <button
              type="button"
              aria-haspopup="menu"
              className={cx(
                'flex h-6 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-ui-sm border-0 bg-transparent px-1.5 text-xs font-medium text-text-secondary hover:text-text-primary [.group:is(:hover,:focus-within):not([data-closed])_&]:bg-[color-mix(in_srgb,var(--text-primary)_6%,transparent)] [.group:is(:hover,:focus-within):not([data-closed])_&]:text-text-primary',
                group.active && 'text-accent',
                focusRing,
              )}
            >
              <span className="grid size-4 flex-none place-content-center">{group.icon}</span>
              <span>{group.label}</span>
              {group.dot && <span className={cx('size-1.5 flex-none rounded-full', group.dot)} aria-hidden="true" />}
              {(group.badge ?? 0) > 0 && (
                <span className="grid min-w-[14px] flex-none place-content-center rounded-full bg-accent px-1 text-[9px] font-semibold leading-[14px] text-accent-ink">
                  {group.badge}
                </span>
              )}
            </button>
            <div
              className={cx(
                'fixed z-50',
                closed === group.id ? 'hidden' : 'hidden group-focus-within:block group-hover:block',
              )}
              style={{ left: anchor.left, top: anchor.top, paddingTop: anchor.pad }}
            >
              <Panel className="min-w-[210px] max-w-[300px] rounded-t-none! border-t-0! bg-surface-1! p-1 shadow-pop backdrop-blur-none!" role="menu" aria-label={group.label}>
                <div className="px-2 pb-1 pt-1.5">
                  <div className="text-[10px] font-semibold uppercase tracking-[0.08em] text-text-muted">{group.label}</div>
                  {group.header && <div className="mt-0.5 text-[11px] leading-snug text-text-secondary">{group.header}</div>}
                </div>
                {group.items.map((entry, index) => entry === 'separator' ? (
                  <hr key={`sep-${index}`} className="mx-1 my-1 border-0 border-t border-hairline" />
                ) : (
                  <button
                    key={entry.id}
                    type="button"
                    role="menuitem"
                    disabled={entry.disabled}
                    aria-pressed={entry.active}
                    title={entry.hint}
                    className={cx(
                      'flex w-full cursor-pointer items-center gap-2 rounded-ui-sm border-0 bg-transparent px-2 py-1 text-left text-xs text-text-secondary hover:not-disabled:bg-[color-mix(in_srgb,var(--text-primary)_7%,transparent)] hover:not-disabled:text-text-primary disabled:cursor-default disabled:opacity-45',
                      entry.active && 'bg-[color-mix(in_srgb,var(--accent)_14%,transparent)] text-accent',
                      entry.danger && 'text-critical',
                      focusRing,
                    )}
                    onClick={() => {
                      setClosed(group.id);
                      (document.activeElement as HTMLElement | null)?.blur();
                      entry.onClick();
                    }}
                  >
                    <span className="grid size-4 flex-none place-content-center">{entry.icon}</span>
                    <span className="min-w-0 flex-1 truncate">{entry.label}</span>
                    {(entry.badge ?? 0) > 0 && <span className="rounded-full bg-accent px-1.5 text-[10px] font-semibold text-accent-ink">{entry.badge}</span>}
                    {entry.keys && <Kbd>{entry.keys}</Kbd>}
                  </button>
                ))}
              </Panel>
            </div>
          </div>
        ))}
      </>
    </nav>
  );
}
