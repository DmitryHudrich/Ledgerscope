import { useState } from 'react';

import { canEditTeam, canvasApi, type CanvasInfo, type Me } from '../../api/account';
import { errorText } from '../Modal';
import { Select } from '../registry/common';
import { Button } from '../ui';

export function HandOver({ canvas, me, onDone }: { canvas: CanvasInfo; me: Me; onDone: (canvas: CanvasInfo) => void }) {
  const teams = me.teams.filter((team) => canEditTeam(team.role));
  const [picked, setPicked] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const team = teams.find((item) => item.id === picked) ?? teams[0];
  if (!team) return null;

  const hand = async () => {
    if (!window.confirm(`Hand “${canvas.title}” to ${team.name}? Every member will see it, and it cannot become personal again.`)) return;
    setBusy(true);
    setError(null);
    try {
      onDone(await canvasApi.transfer(canvas.id, team.id));
    } catch (cause) {
      setError(errorText(cause));
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-wrap items-center gap-2 border-t border-hairline px-3 py-2 text-[11px] text-text-muted">
      <span>Hand to a team</span>
      <Select className="h-7" aria-label="Team that gets the canvas" value={team.id} disabled={busy} onChange={(event) => setPicked(event.target.value)}>
        {teams.map((item) => <option key={item.id} value={item.id} data-no-i18n>{item.name}</option>)}
      </Select>
      <Button className="h-7 text-xs" disabled={busy} onClick={() => void hand()}>Hand over</Button>
      {error && <span className="text-critical" role="alert">{error}</span>}
    </div>
  );
}
