import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';

import { IconChevron } from '../Icons';
import { Button, Panel, cx, focusRing } from '../ui';

interface Tab {
  id: string;
  title: string;
  copy: number;
  icon: ReactNode;
}

interface Props {
  tabs: Tab[];
  activeId: string;
  onPick: (id: string) => void;
}

export function TabOverflow({ tabs, activeId, onPick }: Props) {
  const anchor = useRef<HTMLDivElement>(null);
  const [overflowing, setOverflowing] = useState(false);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const tabKey = tabs.map((tab) => tab.id).join('|');

  useLayoutEffect(() => {
    const strip = anchor.current?.parentElement?.querySelector<HTMLElement>('[role="tablist"]');
    if (!strip) return;
    const measure = () => setOverflowing(strip.scrollWidth > strip.clientWidth + 1);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(strip);
    return () => observer.disconnect();
  }, [tabKey]);

  useLayoutEffect(() => {
    const strip = anchor.current?.parentElement?.querySelector<HTMLElement>('[role="tablist"]');
    const active = strip?.querySelector<HTMLElement>('[aria-selected="true"]');
    if (!strip || !active) return;
    const left = active.offsetLeft;
    const right = left + active.offsetWidth;
    if (left < strip.scrollLeft) strip.scrollLeft = left;
    else if (right > strip.scrollLeft + strip.clientWidth) strip.scrollLeft = right - strip.clientWidth;
  }, [activeId, tabKey]);

  useEffect(() => {
    if (!menu) return;
    const close = (event: Event) => {
      if (event.target instanceof Element && event.target.closest('[data-tab-overflow]')) return;
      setMenu(null);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      setMenu(null);
    };
    window.addEventListener('pointerdown', close, true);
    window.addEventListener('keydown', key, true);
    window.addEventListener('resize', close);
    return () => {
      window.removeEventListener('pointerdown', close, true);
      window.removeEventListener('keydown', key, true);
      window.removeEventListener('resize', close);
    };
  }, [menu]);

  if (!overflowing && !menu) return <div ref={anchor} className="hidden" />;

  return (
    <div ref={anchor} data-tab-overflow className="flex-none">
      <Button
        variant="ghost"
        icon
        aria-haspopup="menu"
        aria-expanded={!!menu}
        aria-label="All tabs"
        title="All tabs"
        onClick={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          setMenu(menu ? null : { x: box.right, y: box.bottom + 4 });
        }}
      >
        <IconChevron size={14} />
      </Button>
      {menu && (
        <Panel
          className="fixed z-50 min-w-[180px] -translate-x-full bg-surface-1 p-1 shadow-pop"
          style={{ left: menu.x, top: menu.y }}
          role="menu"
          aria-label="All tabs"
        >
          {tabs.map((tab) => (
            <button
              key={tab.id}
              type="button"
              role="menuitemradio"
              aria-checked={tab.id === activeId}
              className={cx(
                'flex h-7 w-full cursor-pointer items-center gap-2 rounded-ui-sm border-0 bg-transparent px-2 text-left text-xs text-text-secondary hover:bg-[color-mix(in_srgb,var(--text-primary)_7%,transparent)] hover:text-text-primary',
                tab.id === activeId && 'bg-[color-mix(in_srgb,var(--accent)_14%,transparent)] text-accent',
                focusRing,
              )}
              onClick={() => {
                setMenu(null);
                onPick(tab.id);
              }}
            >
              <span className="grid size-4 flex-none place-content-center [&_svg]:size-[13px]">{tab.icon}</span>
              <span className="min-w-0 flex-1 truncate">{tab.title}{tab.copy > 1 && <span data-no-i18n>{` ${tab.copy}`}</span>}</span>
            </button>
          ))}
        </Panel>
      )}
    </div>
  );
}
