import { addressName, useLabelDisplay } from '../lib/labelDisplay';
import { CopyAddress } from './CopyAddress';
import { Button, cx, focusRing } from './ui';

interface Props {
  kept: string[];
  onCenter: (address: string) => void;
  onDrop: (address: string) => void;
}

export function KeptAddresses({ kept, onCenter, onDrop }: Props) {
  useLabelDisplay();

  return (
    <section className="grid gap-1.5">
      <h4 className="m-0 flex items-baseline gap-1.5 text-[10px] uppercase tracking-[0.07em] text-text-muted">
        <span>Kept addresses</span>
        {kept.length > 0 && <span className="tabular-nums" data-no-i18n>{kept.length}</span>}
      </h4>
      {kept.length === 0 && <p className="m-0 text-[11px] text-text-muted">Select an address and press Shift+E to keep it in the entity view.</p>}
      {kept.length > 0 && (
        <ul className="m-0 max-h-60 list-none overflow-y-auto overscroll-contain rounded-ui-sm border border-hairline p-0 text-xs">
          {kept.map((address) => (
            <li key={address} className="flex items-center gap-1 border-b border-hairline px-2 py-1 font-mono-ui text-[11.5px] last:border-b-0">
              <button type="button" className={cx('min-w-0 cursor-pointer truncate border-0 bg-transparent p-0 font-inherit text-accent hover:underline', focusRing)} title={address} onClick={() => onCenter(address)}>
                {addressName(address, 8, 6)}
              </button>
              <CopyAddress address={address} />
              <Button variant="ghost" className="ml-auto h-6 px-1.5" title="Remove" onClick={() => onDrop(address)}>×</Button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
