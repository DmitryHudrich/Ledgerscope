import { useState } from 'react';
import { t } from '../i18n';
import { partyName, type PassageSummary } from '../lib/passages';

interface Props {
  items: PassageSummary[];
  looking: boolean;
  roots: ReadonlySet<string>;
  onShow: (node: string) => void;
  onFollow: (address: string) => void;
}

const WHY: Record<PassageSummary['status'], string> = {
  linked: 'Both sides found',
  not_found: 'The other side is not found',
  chain_not_served: 'That network is not connected',
  unsearchable: 'This bridge cannot be searched',
  not_followed: 'The other side is not followed',
  limit_reached: 'Too many bridge transfers',
  failed: 'The search failed, try again',
};

export function BridgePanel({ items, looking, roots, onShow, onFollow }: Props) {
  const [open, setOpen] = useState(true);
  if (items.length === 0 && !looking) return null;
  const lost = items.filter((item) => !item.linked).length;

  return (
    <div className="pointer-events-auto absolute bottom-3 left-3 z-10 flex w-80 max-w-[calc(100%-1.5rem)] flex-col overflow-hidden rounded-lg border border-border bg-surface shadow-lg">
      <button type="button" className="flex items-center justify-between gap-2 px-3 py-2 text-left text-xs font-medium text-text" aria-expanded={open} onClick={() => setOpen((value) => !value)}>
        <span>{t('Bridges')} · {items.length}{lost > 0 && <span className="text-text-muted"> · {t('open ends')}: {lost}</span>}</span>
        <span className="text-text-muted">{looking ? t('Looking…') : open ? '▾' : '▸'}</span>
      </button>
      {open && items.length > 0 && (
        <ul className="m-0 max-h-60 list-none overflow-auto border-t border-border p-0">
          {items.map((item) => (
            <li key={item.id} className="border-b border-border px-3 py-2 last:border-b-0">
              <button type="button" className="block w-full text-left text-xs text-text hover:underline" onClick={() => onShow(item.node)}>
                {item.title}
              </button>
              <div className="mt-0.5 text-[11px] text-text-muted">
                {item.amount}
                {item.from && <> · {partyName(item.from)}</>}
                {item.to && <> → {partyName(item.to)}</>}
              </div>
              {!item.linked && <div className="mt-0.5 text-[11px] text-text-muted">{t(WHY[item.status])}</div>}
              {item.linked && (
                <div className="mt-1 flex gap-2">
                  {[item.from, item.to].map((party, index) => party && !roots.has(party) && (
                    <button key={party} type="button" className="text-[11px] text-accent hover:underline" onClick={() => onFollow(party)}>
                      {t(index === 0 ? 'Load the sender' : 'Continue at the receiver')}
                    </button>
                  ))}
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
