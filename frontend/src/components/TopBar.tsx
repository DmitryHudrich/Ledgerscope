import type { ReactNode } from 'react';

import type { ChainInfo } from '../api/types';
import type { Theme } from '../lib/theme';
import { setLanguage, useLanguage } from '../i18n';
import { IconMoon, IconSun } from './Icons';
import { ChainPicker } from './ChainPicker';
import { Button } from './ui';

interface Props {
  chains: ChainInfo[];
  chain: ChainInfo | null;
  defaultChain: number | null;
  onChainChange: (chainId: number) => void;
  onChainsRefresh: () => void;
  allNetworks: boolean;
  onAllNetworks: (on: boolean) => void;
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
  allNetworks,
  onAllNetworks,
  loading,
  theme,
  onThemeChange,
  menuSlot,
  canvasSlot,
  accountSlot,
}: Props) {
  const language = useLanguage();
  return (
    <header className="relative z-40 grid gap-[3px] border-b border-hairline bg-surface-1 px-1.5 py-[3px]">
      <div className="flex min-h-6 items-center gap-0.5 max-[1100px]:flex-wrap">
        <ChainPicker
          chains={chains}
          chain={chain}
          defaultChain={defaultChain}
          disabled={loading}
          onChange={onChainChange}
          onOpen={onChainsRefresh}
          all={allNetworks}
          onAll={onAllNetworks}
        />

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
          <Button
            variant="ghost"
            className="h-6 min-w-7 px-1.5 text-[11px] font-semibold"
            onClick={() => setLanguage(language === 'ru' ? 'en' : 'ru')}
            title={language === 'ru' ? 'Interface language: Русский. Switch to English' : 'Interface language: English. Switch to Russian'}
            aria-label="Interface language"
            data-no-i18n
          >
            {language === 'ru' ? 'RU' : 'EN'}
          </Button>
          {accountSlot}
        </div>
      </div>
    </header>
  );
}
