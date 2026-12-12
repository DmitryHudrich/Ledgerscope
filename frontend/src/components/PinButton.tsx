import { IconPin } from './Icons';
import { Button } from './ui';

export function PinButton({ pinned, onToggle, className }: { pinned: boolean; onToggle: () => void; className?: string }) {
  return (
    <Button
      variant="ghost"
      icon
      className={className}
      aria-pressed={pinned}
      aria-label={pinned ? 'Unpin panel' : 'Pin panel'}
      title={pinned ? 'Pinned: stays open when you click elsewhere' : 'Pin: keep open when you click elsewhere'}
      onClick={onToggle}
    >
      <IconPin size={14} />
    </Button>
  );
}
