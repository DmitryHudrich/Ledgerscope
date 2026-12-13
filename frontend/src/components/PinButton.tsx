import { IconPin, IconPinFilled } from './Icons';
import { Button, cx } from './ui';

export function PinButton({ pinned, onToggle, className }: { pinned: boolean; onToggle: () => void; className?: string }) {
  return (
    <Button
      variant="ghost"
      icon
      className={cx(pinned ? 'text-text-primary' : 'text-text-muted', className)}
      role="switch"
      aria-checked={pinned}
      aria-label={pinned ? 'Unpin panel' : 'Pin panel'}
      title={pinned ? 'Pinned: stays open when you click elsewhere' : 'Pin: keep open when you click elsewhere'}
      onClick={onToggle}
    >
      {pinned ? <IconPinFilled size={14} /> : <IconPin size={14} />}
    </Button>
  );
}
