import { arkhamLink, explorerLink } from '../lib/chain';
import type { ChainInfo } from '../api/types';
import { IconArkham, IconExternal } from './Icons';
import { cx, focusRing } from './ui';

const LINK = 'inline-grid size-5 flex-none cursor-pointer place-items-center rounded-[4px] align-middle text-text-muted hover:bg-[color-mix(in_srgb,var(--text-primary)_8%,transparent)] hover:text-text-primary';

export function ExternalLinks({ chain, value, kind = 'address' }: { chain: ChainInfo | null; value: string; kind?: 'address' | 'tx' }) {
  const links = [
    { link: explorerLink(chain, value, kind), Icon: IconExternal },
    { link: arkhamLink(chain, value, kind), Icon: IconArkham },
  ];
  return (
    <>
      {links.map(({ link, Icon }) => link && (
        <a key={link.name} href={link.url} target="_blank" rel="noopener noreferrer" className={cx(LINK, focusRing)} title={`Open in ${link.name}`} aria-label={`Open in ${link.name}`} onClick={(event) => event.stopPropagation()}>
          <Icon size={12} />
        </a>
      ))}
    </>
  );
}
