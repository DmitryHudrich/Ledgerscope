import type { ReactNode } from 'react';

import type { ChainInfo } from '../api/types';
import type { Theme } from '../lib/theme';
import { IconMoon, IconSun } from './Icons';
import { ChainPicker } from './ChainPicker';
import { Button } from './ui';

interface Props {
  chains: ChainInfo[];
  chain: ChainInfo | null;
  defaultChain: number | null;
  onChainChange: (chainId: number) => void;
  onChainsRefresh: () => void;
  loading: boolean;
  theme: Theme;
  onThemeChange: (next: Theme) => void;
  menuSlot?: ReactNode;
  canvasSlot?: ReactNode;
  accountSlot?: ReactNode;
}

export function TopBar({
  chains,
  chain,
  defaultChain,
  onChainChange,
  onChainsRefresh,
  loading,
  theme,
  onThemeChange,
  menuSlot,
  canvasSlot,
  accountSlot,
}: Props) {
  return (
    <header className="relative z-40 grid gap-[3px] border-b border-hairline bg-surface-1 px-1.5 py-[3px]">
      <div className="flex min-h-6 items-center gap-1.5 max-[1100px]:flex-wrap">
        <ChainPicker
          chains={chains}
          chain={chain}
          defaultChain={defaultChain}
          disabled={loading}
          onChange={onChainChange}
          onOpen={onChainsRefresh}
        />

        {menuSlot && <span className="h-4 w-px flex-none bg-hairline-strong" aria-hidden="true" />}
        {menuSlot}

        <div className="flex-1" />

        <div className="ml-auto flex min-w-0 items-center gap-1">
          {canvasSlot}
          <Button
            variant="ghost"
            icon
            onClick={() => onThemeChange(theme === 'dark' ? 'light' : 'dark')}
            title={theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'}
            aria-label={theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'}
          >
            {theme === 'dark' ? <IconSun /> : <IconMoon />}
          </Button>
          {accountSlot}
        </div>
      </div>
    </header>
  );
}
