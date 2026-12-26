import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

import { labelApi, type Me, type UserLabel } from '../../api/account';
import { KIND_TITLE, humanize, scopeRequest, type Entity } from '../../api/registry';
import type { ChainInfo } from '../../api/types';
import { downloadJson } from '../../lib/exportGraph';
import { MAX_FILE_BYTES, allEntities, buildExport, loadCurrent, parseExchange, type Current, type ExchangeFile } from '../../lib/registryExchange';
import {
  applyImport,
  defaultCategories,
  defaultEntities,
  defaultFields,
  entityPlan,
  labelChoice,
  labelStates,
  type Choices,
  type Outcome,
  type Progress,
} from '../../lib/registryImport';
import { FormError, Modal, errorText } from '../Modal';
import { Button, Checkbox, Input, cx, focusRing } from '../ui';
import { RiskBadge, ScopePicker, ScopeTag } from './common';
import { EntitiesStep } from './ExchangeEntities';
import { LabelsStep } from './ExchangeLabels';
import { SchemaStep, schemaProblem } from './ExchangeSchema';

type Mode = 'import' | 'export';
type Step = 'file' | 'schema' | 'entities' | 'labels' | 'result';

const STEP_TITLE: Record<Step, string> = {
  file: 'File',
  schema: 'Fields and categories',
  entities: 'Entities',
  labels: 'Labels',
  result: 'Result',
};

const PROGRESS_TITLE: Record<Progress['step'], string> = {
  schema: 'Fields and categories',
  entities: 'Entities',
  relations: 'Relations',
  labels: 'Labels',
};

const PAGE = 200;

export function ExchangeDialog({ me, chains, onLabelsChanged, onClose }: {
  me: Me;
  chains: ChainInfo[];
  onLabelsChanged: (addresses: string[]) => void;
  onClose: () => void;
}) {
  const [mode, setMode] = useState<Mode>('import');
  const [guarded, setGuarded] = useState<'busy' | 'open' | null>(null);
  const [leaving, setLeaving] = useState(false);

  const close = useCallback(() => {
    if (guarded === null) onClose();
    else if (guarded === 'open') setLeaving(true);
  }, [guarded, onClose]);

  return (
    <Modal
      title="Import and export"
      subtitle="Entities, their addresses and facts, labels, fields and categories in one file"
      width="xl"
      onClose={close}
    >
      <div className="grid grid-cols-[minmax(0,1fr)] gap-4">
        {leaving && (
          <div className="flex flex-wrap items-center gap-2 rounded-ui-sm border border-critical px-3 py-2 text-xs" role="alert">
            <span className="flex-1">Close the window? Nothing was imported yet, your choices will be lost.</span>
            <Button onClick={() => setLeaving(false)}>Stay</Button>
            <Button className="text-critical" onClick={onClose}>Close</Button>
          </div>
        )}
        <div className="flex gap-1" role="tablist">
          {(['import', 'export'] as Mode[]).map((item) => (
            <Button key={item} role="tab" className="h-8 px-3" aria-selected={mode === item} aria-pressed={mode === item} disabled={guarded !== null} onClick={() => setMode(item)}>
              {item === 'import' ? 'Import' : 'Export'}
            </Button>
          ))}
        </div>
        {mode === 'import'
          ? <ImportPane me={me} chains={chains} onGuard={setGuarded} onLabelsChanged={onLabelsChanged} onClose={onClose} />
          : <ExportPane me={me} chains={chains} />}
      </div>
    </Modal>
  );
}

function ImportPane({ me, chains, onGuard, onLabelsChanged, onClose }: {
  me: Me;
  chains: ChainInfo[];
  onGuard: (state: 'busy' | 'open' | null) => void;
  onLabelsChanged: (addresses: string[]) => void;
  onClose: () => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  const stop = useRef(false);
  const [step, setStep] = useState<Step>('file');
  const [file, setFile] = useState<ExchangeFile | null>(null);
  const [current, setCurrent] = useState<Current | null>(null);
  const [choices, setChoices] = useState<Choices | null>(null);
  const [scope, setScope] = useState('user');
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [over, setOver] = useState(false);
  const curator = me.registry_curator ?? false;

  useEffect(() => {
    onGuard(busy ? 'busy' : file && step !== 'result' ? 'open' : null);
    return () => onGuard(null);
  }, [busy, file, onGuard, step]);

  const open = async (picked: File | undefined) => {
    if (!picked || busy) return;
    setError(null);
    setBusy(true);
    try {
      if (picked.size > MAX_FILE_BYTES) throw new Error('The file is larger than 64 MB.');
      const parsed = parseExchange(await picked.text());
      if (parsed.entities.length + parsed.labels.length === 0) throw new Error('The file holds no entities and no labels.');
      const { current: loaded, matches } = await loadCurrent(parsed);
      setFile(parsed);
      setCurrent(loaded);
      setChoices({
        scope,
        fields: defaultFields(parsed, loaded, scope, me),
        categories: defaultCategories(parsed, loaded, curator),
        entities: defaultEntities(parsed, loaded, matches),
        labels: {},
        offRelations: new Set(),
      });
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
      if (input.current) input.current.value = '';
    }
  };

  const changeScope = useCallback((value: string) => {
    setScope(value);
    setChoices((held) => (held && file && current && held.scope !== value
      ? { ...held, scope: value, fields: defaultFields(file, current, value, me), labels: {} }
      : held));
  }, [current, file, me]);

  const reset = () => {
    setFile(null);
    setCurrent(null);
    setChoices(null);
    setOutcome(null);
    setProgress(null);
    setError(null);
    setStep('file');
  };

  const steps = useMemo<Step[]>(() => {
    if (!file) return ['file'];
    return [
      'file',
      ...(file.fields.length + file.categories.length > 0 ? ['schema' as const] : []),
      ...(file.entities.length > 0 ? ['entities' as const] : []),
      ...(file.labels.length > 0 ? ['labels' as const] : []),
      'result',
    ];
  }, [file]);
  const at = steps.indexOf(step);
  const last = file !== null && steps[at + 1] === 'result';
  const blocked = file && current && choices && step === 'schema' ? schemaProblem(file, current, choices) : null;

  const summary = useMemo(() => {
    if (!file || !current || !choices || !last) return null;
    const plans = file.entities.map((entity) => ({ choice: choices.entities[entity.ref], plan: entityPlan(entity, choices, current) }));
    const states = labelStates(file, current, choices.scope);
    return {
      created: plans.filter((item) => item.choice.action === 'create').length,
      merged: plans.filter((item) => item.choice.action === 'merge').length,
      skipped: plans.filter((item) => item.choice.action === 'skip').length,
      labels: states.filter((state, index) => state.state !== 'same' && labelChoice(choices, index, state) !== 'skip').length,
    };
  }, [choices, current, file, last]);

  const apply = async () => {
    if (!file || !current || !choices) return;
    setError(null);
    setBusy(true);
    stop.current = false;
    try {
      const result = await applyImport(file, current, choices, scopeRequest(choices.scope), setProgress, () => stop.current);
      setOutcome(result);
      setStep('result');
      if (result.labels > 0) onLabelsChanged([...new Set(file.labels.map((label) => label.address))]);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
      setProgress(null);
    }
  };

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-3">
      {file && (
        <ol className="m-0 flex list-none flex-wrap gap-x-4 gap-y-1 p-0 text-xs">
          {steps.map((item, index) => (
            <li key={item} className={index === at ? 'font-semibold text-accent' : 'text-text-muted'} aria-current={index === at ? 'step' : undefined}>
              <span className="tabular-nums">{index + 1}. </span><span>{STEP_TITLE[item]}</span>
            </li>
          ))}
        </ol>
      )}
      <FormError message={error} />

      {step === 'file' && (
        <>
          <div
            className={cx('grid justify-items-center gap-2 rounded-ui-sm border border-dashed px-4 py-6 text-center text-xs text-text-secondary', over ? 'border-accent' : 'border-hairline-strong')}
            onDragOver={(event) => { event.preventDefault(); setOver(true); }}
            onDragLeave={() => setOver(false)}
            onDrop={(event) => { event.preventDefault(); setOver(false); void open(event.dataTransfer.files[0]); }}
          >
            <span>{busy ? 'Reading the file and comparing it with your registry…' : 'Drop a registry file here'}</span>
            <Button className="h-8" disabled={busy} onClick={() => input.current?.click()}>{file ? 'Pick another file' : 'Pick a file'}</Button>
            <input ref={input} type="file" accept="application/json,.json" className="hidden" onChange={(event) => void open(event.target.files?.[0])} />
          </div>
          {file && (
            <div className="grid gap-2 rounded-ui-sm border border-hairline p-3 text-xs">
              {file.title && <strong className="text-sm" data-no-i18n>{file.title}</strong>}
              <Counts items={[
                ['Entities', file.entities.length],
                ['Addresses', file.entities.reduce((sum, entity) => sum + entity.addresses.length, 0)],
                ['Facts', file.entities.reduce((sum, entity) => sum + entity.facts.length, 0)],
                ['Relations', file.relations.length],
                ['Labels', file.labels.length],
                ['Fields', file.fields.length],
                ['Categories', file.categories.length],
              ]} />
              {file.dropped.length > 0 && (
                <details>
                  <summary className="cursor-pointer text-critical"><span>Unreadable entries, they will not be imported</span> · {file.dropped.length}</summary>
                  <ul className="m-0 mt-1 max-h-32 overflow-y-auto pl-4" data-no-i18n>{file.dropped.slice(0, PAGE).map((item, index) => <li key={index}>{item}</li>)}</ul>
                </details>
              )}
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-text-secondary">Who sees the imported</span>
                <ScopePicker me={me} value={scope} onChange={changeScope} label="Who sees the imported" />
              </div>
              <p className="m-0 text-[11px] text-text-muted">Every imported record keeps the source, the method and the confidence written in the file.</p>
            </div>
          )}
        </>
      )}

      {file && current && choices && step === 'schema' && (
        <SchemaStep me={me} file={file} current={current} choices={choices} onChange={setChoices} />
      )}
      {file && current && choices && step === 'entities' && (
        <EntitiesStep file={file} current={current} choices={choices} chains={chains} onChange={setChoices} onCurrent={setCurrent} />
      )}
      {file && current && choices && step === 'labels' && (
        <LabelsStep file={file} current={current} choices={choices} chains={chains} onChange={setChoices} />
      )}
      {step === 'result' && outcome && <Result outcome={outcome} />}

      {progress && (
        <div className="grid gap-1 text-xs text-text-secondary" role="status">
          <span><span>{PROGRESS_TITLE[progress.step]}</span> <span className="tabular-nums">{progress.done} / {progress.total}</span></span>
          <progress className="h-1.5 w-full accent-accent" max={Math.max(1, progress.total)} value={progress.done} />
        </div>
      )}

      {file && step !== 'result' && (
        <div className="flex flex-wrap items-center gap-2 border-t border-hairline pt-3">
          {summary && (
            <Counts items={[['New entities', summary.created], ['Merged', summary.merged], ['Skipped', summary.skipped], ['Labels', summary.labels]]} />
          )}
          {blocked && <span className="text-xs text-critical" role="alert">{blocked}</span>}
          <span className="ml-auto flex gap-2">
            {busy && progress
              ? <Button className="h-8" onClick={() => { stop.current = true; }}>Stop</Button>
              : at > 0 && <Button className="h-8" onClick={() => setStep(steps[at - 1])}>Back</Button>}
            {last
              ? <Button variant="primary" className="h-8" disabled={busy || blocked !== null} onClick={() => void apply()}>Import</Button>
              : <Button variant="primary" className="h-8" disabled={busy || blocked !== null} onClick={() => setStep(steps[at + 1])}>Next</Button>}
          </span>
        </div>
      )}
      {step === 'result' && (
        <div className="flex justify-end gap-2 border-t border-hairline pt-3">
          <Button className="h-8" onClick={reset}>Import another file</Button>
          <Button variant="primary" className="h-8" onClick={onClose}>Done</Button>
        </div>
      )}
    </div>
  );
}

export function Counts({ items }: { items: Array<[string, number]> }) {
  return (
    <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-text-secondary">
      {items.map(([title, count]) => (
        <span key={title}><span>{title}</span> <strong className="tabular-nums text-text-primary">{count}</strong></span>
      ))}
    </div>
  );
}

function Result({ outcome }: { outcome: Outcome }) {
  return (
    <div className="grid gap-3 text-xs">
      <strong className="text-sm">{outcome.stopped ? 'Stopped, a part is already imported' : 'Import finished'}</strong>
      <Counts items={[
        ['New entities', outcome.created],
        ['Merged', outcome.merged],
        ['Addresses', outcome.addresses],
        ['Facts', outcome.facts],
        ['Relations', outcome.relations],
        ['Labels', outcome.labels],
        ['Fields', outcome.fields],
        ['Categories', outcome.categories],
      ]} />
      {outcome.problems.length > 0 && (
        <div className="grid gap-1">
          <span className="text-critical"><span>Not imported</span> · {outcome.problems.length}</span>
          <ul className="m-0 grid max-h-72 list-none gap-1 overflow-y-auto p-0">
            {outcome.problems.map((item, index) => (
              <li key={index} className="rounded-ui-sm border border-hairline px-2 py-1">
                <strong className="break-all" data-no-i18n>{item.where}</strong> <span className="text-text-secondary">{item.message}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}

function Picker<T>({ title, items, total, idOf, chosen, onChosen, search, onSearch, row }: {
  title: string;
  items: T[];
  total: number;
  idOf: (item: T) => string;
  chosen: ReadonlySet<string>;
  onChosen: (next: Set<string>) => void;
  search: string;
  onSearch: (text: string) => void;
  row: (item: T) => ReactNode;
}) {
  const [shown, setShown] = useState(PAGE);
  const all = items.length > 0 && items.every((item) => chosen.has(idOf(item)));
  const toggle = (id: string, on: boolean) => {
    const next = new Set(chosen);
    if (on) next.add(id);
    else next.delete(id);
    onChosen(next);
  };
  return (
    <section className="grid min-w-0 content-start gap-2 rounded-ui-sm border border-hairline p-3">
      <div className="flex items-baseline gap-2 text-xs">
        <h3 className="m-0 text-sm font-semibold">{title}</h3>
        <span className="tabular-nums text-text-muted">{chosen.size} / {total}</span>
        <Button
          variant="ghost"
          className="ml-auto text-accent"
          disabled={items.length === 0}
          onClick={() => {
            const next = new Set(chosen);
            for (const item of items) {
              if (all) next.delete(idOf(item));
              else next.add(idOf(item));
            }
            onChosen(next);
          }}
        >
          {all ? 'Clear' : 'Select all'}
        </Button>
      </div>
      <Input className="h-8" placeholder="Search" value={search} onChange={(event) => onSearch(event.target.value)} />
      <div className="grid max-h-[320px] content-start overflow-y-auto">
        {items.slice(0, shown).map((item) => (
          <label key={idOf(item)} className="flex cursor-pointer items-center gap-2 rounded-ui-sm px-1 py-1 text-xs hover:bg-[color-mix(in_srgb,var(--text-primary)_5%,transparent)]">
            <input type="checkbox" className={cx('m-0 size-[14px] flex-none accent-accent', focusRing)} checked={chosen.has(idOf(item))} onChange={(event) => toggle(idOf(item), event.target.checked)} />
            {row(item)}
          </label>
        ))}
        {items.length > shown && <Button variant="ghost" onClick={() => setShown(shown + PAGE)}>Show more</Button>}
        {items.length === 0 && <span className="py-2 text-xs text-text-muted">Nothing here</span>}
      </div>
    </section>
  );
}

function ExportPane({ me, chains }: { me: Me; chains: ChainInfo[] }) {
  const [entities, setEntities] = useState<Entity[] | null>(null);
  const [labels, setLabels] = useState<UserLabel[] | null>(null);
  const [pickedEntities, setPickedEntities] = useState<ReadonlySet<string>>(new Set());
  const [pickedLabels, setPickedLabels] = useState<ReadonlySet<string>>(new Set());
  const [entitySearch, setEntitySearch] = useState('');
  const [labelSearch, setLabelSearch] = useState('');
  const [title, setTitle] = useState('');
  const [sensitive, setSensitive] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [notice, setNotice] = useState<{ hiddenFacts: number; clusters: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const names = useMemo(() => new Map(chains.map((chain) => [chain.chain_id, chain.name] as const)), [chains]);

  useEffect(() => {
    let live = true;
    allEntities().then((found) => { if (live) setEntities(found); }).catch((cause: unknown) => { if (live) setError(errorText(cause)); });
    labelApi.list().then((found) => { if (live) setLabels(found); }).catch((cause: unknown) => { if (live) setError(errorText(cause)); });
    return () => { live = false; };
  }, []);

  const shownEntities = useMemo(() => {
    const needle = entitySearch.trim().toLowerCase();
    return (entities ?? []).filter((entity) => !needle
      || [entity.name, ...entity.aliases, ...entity.categories.map((category) => category.name)].some((value) => value.toLowerCase().includes(needle)));
  }, [entities, entitySearch]);
  const shownLabels = useMemo(() => {
    const needle = labelSearch.trim().toLowerCase();
    return (labels ?? []).filter((label) => !needle || label.value.toLowerCase().includes(needle) || label.address.toLowerCase().includes(needle));
  }, [labels, labelSearch]);

  const save = async () => {
    setError(null);
    setNotice(null);
    setProgress({ done: 0, total: pickedEntities.size });
    try {
      const name = title.trim() || 'Ledgerscope registry';
      const result = await buildExport({
        title: name,
        entities: [...pickedEntities],
        labels: (labels ?? []).filter((label) => pickedLabels.has(label.id)),
        sensitive,
      }, (done, total) => setProgress({ done, total }));
      const slug = name.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-|-$/g, '') || 'registry';
      downloadJson(result.document, `${slug}.json`);
      setNotice(result);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setProgress(null);
    }
  };

  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-3">
      <FormError message={error} />
      <div className="grid gap-3 md:grid-cols-2">
        <Picker
          title="Entities"
          items={shownEntities}
          total={entities?.length ?? 0}
          idOf={(entity) => entity.id}
          chosen={pickedEntities}
          onChosen={setPickedEntities}
          search={entitySearch}
          onSearch={setEntitySearch}
          row={(entity) => (
            <>
              <span className="min-w-0 flex-1 truncate" data-no-i18n>{entity.name}</span>
              <span className="text-[10px] text-text-muted">{KIND_TITLE[entity.kind]}</span>
              <RiskBadge risk={entity.risk} />
              <ScopeTag scope={entity.scope} me={me} />
            </>
          )}
        />
        <Picker
          title="Labels"
          items={shownLabels}
          total={labels?.length ?? 0}
          idOf={(label) => label.id}
          chosen={pickedLabels}
          onChosen={setPickedLabels}
          search={labelSearch}
          onSearch={setLabelSearch}
          row={(label) => (
            <>
              <span className="min-w-0 flex-1 truncate" data-no-i18n title={label.address}>{label.value}</span>
              <span className="text-[10px] text-text-muted" data-no-i18n>{names.get(label.chain_id) ?? label.chain_id}</span>
              <span className="text-[10px] text-text-muted">{humanize(label.source.kind)}</span>
            </>
          )}
        />
      </div>
      {(entities === null || labels === null) && !error && <span className="text-xs text-text-muted">Loading…</span>}
      <Checkbox checked={sensitive} onChange={(event) => setSensitive(event.target.checked)}>Include sensitive and unknown facts</Checkbox>
      <p className="m-0 text-[11px] text-text-muted">The file also carries the relations between the chosen entities and the fields and categories they use. Anyone who gets the file can read all of it.</p>
      {notice && (
        <div className="grid gap-1 text-xs text-text-secondary" role="status">
          <span className="text-good">The file is saved</span>
          {notice.hiddenFacts > 0 && <span><span>Facts left out as sensitive, unknown or hidden from you</span>: {notice.hiddenFacts}</span>}
          {notice.clusters > 0 && <span><span>Clusters are not exported, only addresses. Left out</span>: {notice.clusters}</span>}
        </div>
      )}
      <div className="flex flex-wrap items-center gap-2 border-t border-hairline pt-3">
        <Input className="h-8 min-w-[220px] flex-1" placeholder="Name of the file" maxLength={120} value={title} onChange={(event) => setTitle(event.target.value)} />
        {progress && <span className="text-xs tabular-nums text-text-secondary">{progress.done} / {progress.total}</span>}
        <Button variant="primary" className="h-8" disabled={progress !== null || pickedEntities.size + pickedLabels.size === 0} onClick={() => void save()}>Export</Button>
      </div>
    </div>
  );
}
