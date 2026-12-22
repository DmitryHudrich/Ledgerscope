import { useState } from 'react';

import type { Me } from '../../api/account';
import { KIND_TITLE, RELATION_TITLE, humanize, registryApi, type EntityRef, type Relation } from '../../api/registry';
import { formatRelative } from '../../lib/format';
import { FormError, errorText } from '../Modal';
import { Button, cx, focusRing } from '../ui';
import { RelationEditor } from './EntityRegistryPanel';
import { ScopeTag, percent } from './common';

interface Props {
  me: Me;
  relations: Relation[];
  onOpen: (entityId: string) => void;
  onChanged: () => void;
}

export function RelationPanel({ me, relations, onOpen, onChanged }: Props) {
  const [editing, setEditing] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const retire = async (relation: Relation) => {
    setBusy(relation.id);
    setError(null);
    try {
      await registryApi.retireRelation(relation.from.id, relation.id);
      onChanged();
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(null);
    }
  };

  const party = (entity: EntityRef) => (
    <div className="flex min-w-0 items-baseline gap-2">
      <button type="button" className={cx('min-w-0 cursor-pointer truncate border-0 bg-transparent p-0 text-left text-sm font-semibold hover:text-accent', focusRing)} title="Open in registry" onClick={() => onOpen(entity.id)}>
        <span data-no-i18n>{entity.name}</span>
      </button>
      <span className="text-[10px] text-text-muted">{KIND_TITLE[entity.kind]}</span>
    </div>
  );

  return (
    <div className="grid content-start text-xs">
      <FormError message={error} />
      {relations.length === 0 && <p className="m-0 p-3 text-text-muted">No relations yet.</p>}
      {relations.map((relation) => (
        <article key={relation.id} className="grid gap-2 border-b border-hairline p-3">
          {editing === relation.id ? (
            <RelationEditor me={me} relation={relation} onDone={() => { setEditing(null); onChanged(); }} onCancel={() => setEditing(null)} />
          ) : (
            <>
              {party(relation.from)}
              <span className="text-[color:var(--focus)]">{RELATION_TITLE[relation.kind]}</span>
              {party(relation.to)}
              <div className="flex flex-wrap items-center gap-2 text-text-muted">
                <span>{humanize(relation.provenance.method)}</span>
                <span data-no-i18n>{percent(relation.provenance.confidence)}</span>
                <span>{formatRelative(Date.parse(relation.created_at) / 1000)}</span>
                <ScopeTag scope={relation.scope} me={me} />
              </div>
              {relation.provenance.evidence && <p className="m-0 break-words text-text-secondary" data-no-i18n>{relation.provenance.evidence}</p>}
              <div className="flex gap-1.5">
                <Button className="h-7 px-2" onClick={() => setEditing(relation.id)}>Edit relation</Button>
                <Button variant="ghost" className="h-7 px-2 text-critical" disabled={busy === relation.id} onClick={() => void retire(relation)}>Remove relation</Button>
              </div>
            </>
          )}
        </article>
      ))}
    </div>
  );
}
