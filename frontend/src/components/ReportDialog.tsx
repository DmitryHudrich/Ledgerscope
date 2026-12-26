import { useEffect, useMemo, useState, type ReactNode } from 'react';

import { registryApi, type EntityLink, type Field, type GraphEntity } from '../api/registry';
import type { ChainInfo, TraceRisk } from '../api/types';
import type { GraphModel } from '../graph/model';
import type { GraphGroup } from '../lib/groups';
import { caseApi, type LogEntry } from '../api/cases';
import type { CaseData } from '../lib/useCase';
import { buildReport, factKeysOf, type ReportCase, type ReportFiat, type ReportInput } from '../report/build';
import { localize, translate } from '../report/i18n';
import {
  ADDRESS_COLUMNS,
  ENTITY_FIELDS,
  PRESETS,
  TRANSFER_COLUMNS,
  defaultOptions,
  loadOptions,
  saveOptions,
  type ReportFormat,
  type ReportOptions,
} from '../report/options';
import { downloadText, fileStem, printHtml, renderCsv, renderHtml, renderJson, renderMarkdown, tablesOf } from '../report/render';
import { edgeTransfer } from '../api/edges';
import { fiatBook, settleValues, useFiat, valueOf, type FiatSettings } from '../lib/fiat';
import { CurrencySelect } from './Fiat';
import { Modal, errorText } from './Modal';
import { Select } from './registry/common';
import { Button, Checkbox, Input, cx, focusRing } from './ui';
import { oneOf, useStored } from '../lib/stored';

const REPORT_LOG_PAGE = 500;
const MAX_REPORT_LOG = 5000;

export type ReportMode = 'report' | 'data';

interface Props {
  mode: ReportMode;
  model: GraphModel;
  chain: ChainInfo | null;
  span: { from: number; to: number };
  canvasTitle: string | null;
  canvasId: string | null;
  caseData: CaseData | null;
  selected: string[];
  entities: GraphEntity[];
  owner: Map<string, { id: string; name: string }>;
  groups: GraphGroup[];
  links: EntityLink[];
  risk: TraceRisk | null;
  author: string;
  snapshot: (addresses: Set<string>, entities: Set<string>) => string | null;
  onClose: () => void;
}

const FORMATS: Array<{ id: ReportFormat; title: string; hint: string }> = [
  { id: 'pdf', title: 'PDF', hint: 'Opens the print view: choose “Save as PDF”' },
  { id: 'html', title: 'HTML', hint: 'One self-contained page, opens in any browser' },
  { id: 'markdown', title: 'Markdown', hint: 'For wikis, tickets and git' },
  { id: 'csv', title: 'CSV', hint: 'Tables for Excel and LibreOffice' },
  { id: 'json', title: 'JSON', hint: 'Structured data for scripts' },
];

const TABS = [
  ['document', 'Document'],
  ['addresses', 'Addresses'],
  ['entities', 'Entities'],
  ['transfers', 'Transfers'],
  ['aggregation', 'Aggregation'],
  ['privacy', 'Sections & privacy'],
] as const;
type Tab = (typeof TABS)[number][0];

function Group({ title, children, hint }: { title: string; children: ReactNode; hint?: string }) {
  return (
    <fieldset className="m-0 grid min-w-0 gap-1.5 rounded-ui-sm border border-hairline px-3 pb-2.5 pt-1.5">
      <legend className="px-1 text-[11px] font-semibold uppercase tracking-[0.06em] text-text-muted">{title}</legend>
      {hint && <p className="m-0 text-[11px] text-text-muted">{hint}</p>}
      {children}
    </fieldset>
  );
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="grid grid-cols-[minmax(120px,38%)_minmax(0,1fr)] items-center gap-2 text-xs text-text-secondary">
      <span>{label}</span>
      {children}
    </label>
  );
}

function Grid({ children }: { children: ReactNode }) {
  return <div className="grid grid-cols-2 gap-x-3 max-sm:grid-cols-1">{children}</div>;
}

export function ReportDialog(props: Props) {
  const { mode, model, onClose, caseData, canvasId } = props;
  const caseRef = caseData ? `#${caseData.info.number} ${caseData.info.title}`.slice(0, 120) : null;
  const [options, setOptions] = useState<ReportOptions>(() => {
    const loaded = loadOptions();
    const format = mode === 'data' && (loaded.format === 'pdf' || loaded.format === 'html' || loaded.format === 'markdown') ? 'csv' : loaded.format;
    const scope = props.selected.length > 0 ? 'selected' : loaded.addressScope === 'selected' || loaded.addressScope === 'selectedNeighbors' ? 'all' : loaded.addressScope;
    return { ...loaded, format, addressScope: scope, author: loaded.author || props.author, caseRef: caseRef ?? loaded.caseRef };
  });
  const [tab, setTab] = useStored<Tab>('report.tab', 'document', oneOf<Tab>(TABS.map(([id]) => id)));
  const [fields, setFields] = useState<Field[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const set = <K extends keyof ReportOptions>(key: K, value: ReportOptions[K]) => setOptions((current) => ({ ...current, [key]: value }));
  const ru = options.language === 'ru';
  const fiat = useFiat();

  useEffect(() => {
    let alive = true;
    registryApi.fields().then((found) => { if (alive) setFields(found); }).catch(() => { if (alive) setFields([]); });
    return () => { alive = false; };
  }, []);

  const input = useMemo<ReportInput>(() => ({
    model,
    chain: props.chain,
    span: props.span,
    canvasTitle: props.canvasTitle,
    selected: props.selected,
    entities: props.entities,
    owner: props.owner,
    fields,
    case: caseData && { info: caseData.info, comments: caseData.comments, log: [], logCut: false },
    groups: props.groups,
    links: props.links,
    risk: props.risk,
    fiat: null,
    snapshot: null,
  }), [caseData, fields, model, props.canvasTitle, props.chain, props.entities, props.groups, props.links, props.owner, props.risk, props.selected, props.span]);

  const preview = useMemo(() => {
    try {
      const doc = buildReport(input, options);
      const tables = tablesOf(doc);
      return {
        sections: doc.sections.length,
        tables: tables.length,
        rows: tables.reduce((sum, table) => sum + table.rows.length, 0),
        addresses: tables.find((table) => table.id === 'addresses')?.rows.length ?? null,
        transfers: tables.find((table) => table.id === 'transfers')?.rows.length ?? null,
      };
    } catch {
      return null;
    }
  }, [input, options]);

  const factKeys = useMemo(() => factKeysOf(props.entities), [props.entities]);
  const selectedCount = props.selected.length;
  const entityCount = props.entities.length;

  const currency = options.fiatCurrency || fiat.settings.currency || 'USD';
  const freezeValues = async (): Promise<ReportFiat | null> => {
    if (!options.fiat) return null;
    const customRate = currency === fiat.settings.currency ? fiat.settings.customRate : '';
    const then: FiatSettings = { currency, basis: 'transaction', customRate };
    const book = fiatBook(then);
    if (!book) return null;
    const edges = model.links.flatMap((link) => link.txs).filter((edge) => edge.succeeded && edgeTransfer(edge) !== null);
    const todayBook = options.fiatToday ? fiatBook({ ...then, basis: 'now' }) : null;
    await Promise.all([settleValues(book, edges), todayBook ? settleValues(todayBook, edges) : null]);
    return {
      currency,
      customRate,
      at: Math.floor(Date.now() / 1000),
      of: (edge) => valueOf(book, edge),
      today: todayBook ? (edge) => valueOf(todayBook, edge) : null,
    };
  };

  const caseForReport = async (): Promise<ReportCase | null> => {
    if (!caseData || !(options.caseInfo || options.caseLog)) return null;
    const id = caseData.info.id;
    const [info, comments] = await Promise.all([caseApi.open(id), caseApi.comments(id)]);
    const log: LogEntry[] = [];
    let logCut = false;
    if (options.caseLog && !caseData.info.guest) {
      for (;;) {
        const page = await caseApi.log(id, log[log.length - 1]?.id, REPORT_LOG_PAGE);
        log.push(...page);
        if (page.length < REPORT_LOG_PAGE) break;
        if (log.length >= MAX_REPORT_LOG) {
          logCut = true;
          break;
        }
      }
    }
    return { info, comments, log, logCut };
  };

  const run = async () => {
    setBusy(true);
    setError(null);
    setDone(null);
    try {
      saveOptions(caseRef ? { ...options, caseRef: loadOptions().caseRef } : options);
      const report = { ...input, case: await caseForReport() };
      const snapshot = options.snapshot && (options.format === 'pdf' || options.format === 'html') ? props.snapshot : null;
      const values = await freezeValues();
      const doc = localize(buildReport({ ...report, snapshot, fiat: values }, {
        ...options,
        title: options.title === defaultOptions().title ? translate('Investigation report', options.language) : options.title,
      }), options.language);
      const stem = fileStem(doc.title);
      switch (options.format) {
        case 'pdf':
          await printHtml(renderHtml(doc));
          setDone(ru ? 'Открыто окно печати. Выберите «Сохранить как PDF».' : 'The print view is open. Choose “Save as PDF”.');
          break;
        case 'html':
          downloadText(renderHtml(doc), `${stem}.html`, 'text/html;charset=utf-8');
          break;
        case 'markdown':
          downloadText(renderMarkdown(doc), `${stem}.md`, 'text/markdown;charset=utf-8');
          break;
        case 'json':
          downloadText(renderJson(doc), `${stem}.json`, 'application/json');
          break;
        case 'csv': {
          const files = renderCsv(doc);
          files.forEach((file, index) => {
            window.setTimeout(() => downloadText(`﻿${file.content}`, `${stem}-${file.name}.csv`, 'text/csv;charset=utf-8'), index * 250);
          });
          setDone(files.length > 1 ? `${files.length} CSV files. The browser may ask to allow several downloads.` : null);
          break;
        }
      }
      if (canvasId) await caseApi.exported(canvasId).catch(() => setError('The report is ready, but the activity log did not record it.'));
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  const checkboxes = <K extends string>(labels: Record<K, string>, value: Record<K, boolean>, onChange: (next: Record<K, boolean>) => void) => (
    <Grid>
      {(Object.keys(labels) as K[]).map((key) => (
        <Checkbox key={key} checked={value[key]} onChange={(event) => onChange({ ...value, [key]: event.target.checked })}>
          {labels[key]}
        </Checkbox>
      ))}
    </Grid>
  );

  const document = options.format === 'pdf' || options.format === 'html' || options.format === 'markdown';

  const footer = (
    <div className="flex flex-wrap items-center gap-2">
      <span className="mr-auto text-[11px] text-text-muted" role="status">
        {preview
          ? `${preview.sections} sections · ${preview.tables} tables · ${preview.rows.toLocaleString('en-US')} rows${preview.addresses !== null ? ` · ${preview.addresses} addresses` : ''}${preview.transfers !== null ? ` · ${preview.transfers} transfers` : ''}`
          : ''}
      </span>
      <Button variant="ghost" onClick={() => setOptions({ ...defaultOptions(), format: options.format, language: options.language, author: options.author })}>Reset</Button>
      <Button variant="ghost" onClick={onClose}>Close</Button>
      <Button variant="primary" disabled={busy || !preview} onClick={() => void run()}>
        {busy ? 'Building…' : options.format === 'pdf' ? 'Open PDF' : `Download ${FORMATS.find((format) => format.id === options.format)?.title}`}
      </Button>
    </div>
  );

  return (
    <Modal title={mode === 'report' ? 'Report' : 'Export data'} subtitle="Everything is built in your browser from what is on the canvas" onClose={onClose} footer={footer} width="lg">
      <div className="grid gap-3">
        <div className="flex flex-wrap gap-1.5" role="radiogroup" aria-label="Format">
          {FORMATS.map((format) => (
            <button
              key={format.id}
              type="button"
              role="radio"
              aria-checked={options.format === format.id}
              title={format.hint}
              className={cx('cursor-pointer rounded-ui-sm border px-3 py-1.5 text-left text-xs', focusRing, options.format === format.id ? 'border-accent bg-[color-mix(in_srgb,var(--accent)_10%,transparent)] text-text-primary' : 'border-hairline text-text-secondary hover:border-hairline-strong')}
              onClick={() => set('format', format.id)}
            >
              <span className="block font-semibold">{format.title}</span>
              <span className="block text-[10px] text-text-muted">{format.hint}</span>
            </button>
          ))}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <Row label="Language">
            <Select value={options.language} onChange={(event) => set('language', event.target.value as ReportOptions['language'])}>
              <option value="en">English</option>
              <option value="ru">Русский</option>
            </Select>
          </Row>
          <span className="text-[11px] text-text-muted">Presets:</span>
          {PRESETS.map((preset) => (
            <Button key={preset.id} variant="ghost" className="h-7 px-2 text-xs" title={preset.hint} onClick={() => setOptions((current) => preset.apply(current))}>
              {preset.title}
            </Button>
          ))}
        </div>

        <label className={cx('flex items-start gap-2 rounded-ui-sm border px-3 py-2 text-xs', options.sensitive ? 'border-critical' : 'border-hairline')}>
          <input type="checkbox" className={cx('m-0 mt-0.5 size-[15px] accent-accent', focusRing)} checked={options.sensitive} onChange={(event) => set('sensitive', event.target.checked)} />
          <span>
            <b>Include sensitive information</b>
            <span className="block text-text-muted">
              Facts of fields marked sensitive, facts with unregistered keys, values of sensitive fields that link entities, and the evidence behind attributions and facts. The basis of relations is always included. Off by default and never remembered between exports.
            </span>
          </span>
        </label>

        <div className="flex flex-wrap gap-1 border-b border-hairline" role="tablist">
          {TABS.map(([id, title]) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={tab === id}
              className={cx('-mb-px cursor-pointer border-b-2 px-2.5 py-1.5 text-xs', focusRing, tab === id ? 'border-accent text-text-primary' : 'border-transparent text-text-secondary hover:text-text-primary')}
              onClick={() => setTab(id)}
            >
              {title}
            </button>
          ))}
        </div>

        <div className="grid max-h-[52vh] gap-3 overflow-y-auto pr-1" role="tabpanel">
          {tab === 'document' && (
            <>
              <Group title="Title page">
                <Row label="Title"><Input className="h-8 text-xs" maxLength={160} value={options.title} onChange={(event) => set('title', event.target.value)} /></Row>
                <Row label="Subtitle"><Input className="h-8 text-xs" maxLength={200} value={options.subtitle} onChange={(event) => set('subtitle', event.target.value)} /></Row>
                <Row label="Prepared by"><Input className="h-8 text-xs" maxLength={120} value={options.author} onChange={(event) => set('author', event.target.value)} /></Row>
                <Row label="Case or ticket"><Input className="h-8 text-xs" maxLength={120} value={options.caseRef} onChange={(event) => set('caseRef', event.target.value)} /></Row>
                <Row label="Marking">
                  <Select value={options.classification} onChange={(event) => set('classification', event.target.value as ReportOptions['classification'])}>
                    <option value="none">None</option>
                    <option value="confidential">Confidential</option>
                    <option value="restricted">Restricted</option>
                  </Select>
                </Row>
                <label className="grid gap-1 text-xs text-text-secondary">
                  Summary, shown before the data
                  <textarea className={cx('min-h-[72px] rounded-ui-sm border border-hairline bg-plane px-2 py-1.5 text-xs', focusRing)} maxLength={20000} value={options.summary} onChange={(event) => set('summary', event.target.value)} />
                </label>
              </Group>
              {document && (
                <Group title="Layout">
                  <Grid>
                    <Checkbox checked={options.cover} onChange={(event) => set('cover', event.target.checked)}>Cover page</Checkbox>
                    <Checkbox checked={options.toc} onChange={(event) => set('toc', event.target.checked)}>Table of contents</Checkbox>
                    <Checkbox checked={options.snapshot} disabled={options.format === 'markdown'} onChange={(event) => set('snapshot', event.target.checked)}>Picture of the graph</Checkbox>
                    <Checkbox checked={options.methodology} onChange={(event) => set('methodology', event.target.checked)}>Method and sources</Checkbox>
                    {caseData && <Checkbox checked={options.caseInfo} onChange={(event) => set('caseInfo', event.target.checked)}>Case and unresolved questions</Checkbox>}
                    {caseData && !caseData.info.guest && <Checkbox checked={options.caseLog} onChange={(event) => set('caseLog', event.target.checked)}>Case activity log</Checkbox>}
                  </Grid>
                  {options.format === 'pdf' && (
                    <>
                      <Row label="Paper">
                        <Select value={options.pageSize} onChange={(event) => set('pageSize', event.target.value as ReportOptions['pageSize'])}>
                          <option value="A4">A4</option>
                          <option value="Letter">Letter</option>
                          <option value="Legal">Legal</option>
                        </Select>
                      </Row>
                      <Row label="Orientation">
                        <Select value={options.orientation} onChange={(event) => set('orientation', event.target.value as ReportOptions['orientation'])}>
                          <option value="portrait">Portrait</option>
                          <option value="landscape">Landscape, for wide tables</option>
                        </Select>
                      </Row>
                    </>
                  )}
                  {options.format !== 'markdown' && (
                    <Row label="Text size">
                      <Select value={options.fontSize} onChange={(event) => set('fontSize', event.target.value as ReportOptions['fontSize'])}>
                        <option value="small">Small, more fits on a page</option>
                        <option value="normal">Normal</option>
                        <option value="large">Large</option>
                      </Select>
                    </Row>
                  )}
                </Group>
              )}
              <Group title="Formatting">
                <Row label="Times">
                  <Select value={options.timezone} onChange={(event) => set('timezone', event.target.value as ReportOptions['timezone'])}>
                    <option value="utc">UTC</option>
                    <option value="local">My time zone</option>
                  </Select>
                </Row>
                <Row label="Addresses">
                  <Select value={options.addressStyle} onChange={(event) => set('addressStyle', event.target.value as ReportOptions['addressStyle'])}>
                    <option value="full">Full</option>
                    <option value="short">Shortened</option>
                  </Select>
                </Row>
                <Row label="Decimals in amounts">
                  <Select value={String(options.precision)} onChange={(event) => set('precision', Number(event.target.value))}>
                    {[0, 2, 4, 6, 8, 18].map((value) => <option key={value} value={value}>{value}</option>)}
                    <option value="-1">All, exact</option>
                  </Select>
                </Row>
                <Checkbox checked={options.thousands} onChange={(event) => set('thousands', event.target.checked)}>Thousands separators</Checkbox>
                {(options.format === 'csv' || options.format === 'json') && (
                  <Checkbox checked={options.jsonRaw} onChange={(event) => set('jsonRaw', event.target.checked)}>Raw values: amounts in base units, full addresses, unix times</Checkbox>
                )}
                {options.format === 'csv' && (
                  <>
                    <Row label="Files">
                      <Select value={options.csvLayout} onChange={(event) => set('csvLayout', event.target.value as ReportOptions['csvLayout'])}>
                        <option value="separate">One file per table</option>
                        <option value="single">All tables in one file</option>
                      </Select>
                    </Row>
                    <Row label="Separator">
                      <Select value={options.csvDelimiter} onChange={(event) => set('csvDelimiter', event.target.value as ReportOptions['csvDelimiter'])}>
                        <option value=",">Comma</option>
                        <option value=";">Semicolon, for Excel with a comma decimal</option>
                        <option value={'\t'}>Tab</option>
                      </Select>
                    </Row>
                  </>
                )}
              </Group>
            </>
          )}

          {tab === 'addresses' && (
            <>
              <Group title="Which addresses">
                <Row label="Take">
                  <Select value={options.addressScope} onChange={(event) => set('addressScope', event.target.value as ReportOptions['addressScope'])}>
                    <option value="selected" disabled={selectedCount === 0}>Selected on the canvas ({selectedCount})</option>
                    <option value="selectedNeighbors" disabled={selectedCount === 0}>Selected and their direct counterparties</option>
                    <option value="entities" disabled={entityCount === 0}>Addresses of the chosen entities</option>
                    <option value="all">Everything on the canvas ({model.nodes.length})</option>
                    <option value="roots">Only the roots of the search</option>
                    <option value="attributed">Only addresses with an entity</option>
                    <option value="unattributed">Only addresses without an entity</option>
                    <option value="labeled">Only labeled addresses</option>
                    <option value="custom">A list I paste</option>
                  </Select>
                </Row>
                {options.addressScope === 'entities' && <p className="m-0 text-[11px] text-text-muted">Pick the entities on the Entities tab.</p>}
                {options.addressScope === 'custom' && (
                  <textarea
                    className={cx('min-h-[80px] rounded-ui-sm border border-hairline bg-plane px-2 py-1.5 font-mono-ui text-xs', focusRing)}
                    placeholder="One address per line, or separated by commas"
                    value={options.customAddresses}
                    onChange={(event) => set('customAddresses', event.target.value)}
                  />
                )}
                <Grid>
                  <Checkbox checked={options.includeWallets} onChange={(event) => set('includeWallets', event.target.checked)}>Wallets</Checkbox>
                  <Checkbox checked={options.includeContracts} onChange={(event) => set('includeContracts', event.target.checked)}>Contracts</Checkbox>
                </Grid>
                <Row label="At least this many transactions">
                  <Input type="number" min={0} className="h-8 text-xs" value={options.minTxCount} onChange={(event) => set('minTxCount', Math.max(0, Number(event.target.value) || 0))} />
                </Row>
                <Row label="Order">
                  <Select value={options.sortAddresses} onChange={(event) => set('sortAddresses', event.target.value as ReportOptions['sortAddresses'])}>
                    <option value="volume">Biggest native volume first</option>
                    <option value="txs">Most transactions first</option>
                    <option value="first">Earliest activity first</option>
                    <option value="last">Latest activity first</option>
                    <option value="label">By label</option>
                    <option value="address">By address</option>
                  </Select>
                </Row>
                <Row label="At most, 0 for no limit">
                  <Input type="number" min={0} className="h-8 text-xs" value={options.maxAddresses} onChange={(event) => set('maxAddresses', Math.max(0, Number(event.target.value) || 0))} />
                </Row>
              </Group>
              <Group title="Address table">
                <Checkbox checked={options.addressTable} onChange={(event) => set('addressTable', event.target.checked)}>Include the address table</Checkbox>
                {options.addressTable && checkboxes(ADDRESS_COLUMNS, options.addressColumns, (next) => set('addressColumns', next))}
              </Group>
            </>
          )}

          {tab === 'entities' && (
            <>
              <Group title="Entities">
                <Checkbox checked={options.entities} onChange={(event) => set('entities', event.target.checked)}>Describe entities</Checkbox>
                <Row label="Which entities">
                  <Select value={options.entityScope} onChange={(event) => set('entityScope', event.target.value as ReportOptions['entityScope'])}>
                    <option value="ofAddresses">Behind the addresses in the report</option>
                    <option value="all">Every entity on the canvas</option>
                  </Select>
                </Row>
                <EntityPicker entities={props.entities} value={options.entityIds} onChange={(ids) => set('entityIds', ids)} />
              </Group>
              {options.entities && (
                <>
                  <Group title="Entity fields">{checkboxes(ENTITY_FIELDS, options.entityFields, (next) => set('entityFields', next))}</Group>
                  <Group title="Facts" hint={options.sensitive ? undefined : 'Sensitive facts stay out until you turn on sensitive information above.'}>
                    <Checkbox checked={options.facts} onChange={(event) => set('facts', event.target.checked)}>Include facts</Checkbox>
                    {options.facts && factKeys.length > 0 && (
                      <>
                        <Checkbox checked={options.factKeys === null} onChange={(event) => set('factKeys', event.target.checked ? null : [...factKeys])}>All fields</Checkbox>
                        {options.factKeys !== null && (
                          <Grid>
                            {factKeys.map((key) => {
                              const field = fields.find((item) => item.key === key);
                              return (
                                <Checkbox
                                  key={key}
                                  checked={options.factKeys?.includes(key) ?? true}
                                  onChange={(event) => set('factKeys', event.target.checked ? [...(options.factKeys ?? []), key] : (options.factKeys ?? []).filter((item) => item !== key))}
                                >
                                  {field?.label ?? key}{!field ? ' (unregistered)' : field.sensitive ? ' (sensitive)' : ''}
                                </Checkbox>
                              );
                            })}
                          </Grid>
                        )}
                      </>
                    )}
                    {options.facts && <Checkbox checked={options.factProvenance} onChange={(event) => set('factProvenance', event.target.checked)}>Method, source and confidence of each fact</Checkbox>}
                  </Group>
                  <Group title="Relations">
                    <Checkbox checked={options.relations} onChange={(event) => set('relations', event.target.checked)}>Relations between entities, with the basis of each: method, source, confidence, evidence, validity</Checkbox>
                    <Checkbox checked={options.entityLinks} onChange={(event) => set('entityLinks', event.target.checked)}>Links found from shared identity data, such as the same e-mail or handle</Checkbox>
                  </Group>
                </>
              )}
            </>
          )}

          {tab === 'transfers' && (
            <>
              <Group title="Transfers">
                <Row label="Show">
                  <Select value={options.transfers} onChange={(event) => set('transfers', event.target.value as ReportOptions['transfers'])}>
                    <option value="none">No transfer lists, totals are enough</option>
                    <option value="aggregated">Sums per pair of addresses</option>
                    <option value="detailed">Every transfer</option>
                    <option value="both">Sums per pair and every transfer</option>
                  </Select>
                </Row>
                <Row label="Count transfers">
                  <Select value={options.transferScope} onChange={(event) => set('transferScope', event.target.value as ReportOptions['transferScope'])}>
                    <option value="between">Only between the chosen addresses</option>
                    <option value="touching">Touching any chosen address</option>
                  </Select>
                </Row>
              </Group>
              <Group title="Filters" hint="The filters apply to totals, aggregations and lists alike.">
                <Row label="Assets">
                  <Select value={options.assetFilter} onChange={(event) => set('assetFilter', event.target.value as ReportOptions['assetFilter'])}>
                    <option value="all">All</option>
                    <option value="native">Only the native coin</option>
                    <option value="tokens">Only tokens</option>
                  </Select>
                </Row>
                <Row label="Only these symbols"><Input className="h-8 text-xs" placeholder="USDT, USDC" value={options.assetSymbols} onChange={(event) => set('assetSymbols', event.target.value)} /></Row>
                <Row label="Minimum amount"><Input className="h-8 text-xs" inputMode="decimal" placeholder="In the asset's units, e.g. 1000" value={options.minAmount} onChange={(event) => set('minAmount', event.target.value)} /></Row>
                <Row label="From day (UTC)"><Input type="date" className="h-8 text-xs" value={options.dateFrom} onChange={(event) => set('dateFrom', event.target.value)} /></Row>
                <Row label="To day (UTC)"><Input type="date" className="h-8 text-xs" value={options.dateTo} onChange={(event) => set('dateTo', event.target.value)} /></Row>
                <Grid>
                  <Checkbox checked={options.includeSwaps} onChange={(event) => set('includeSwaps', event.target.checked)}>Swaps</Checkbox>
                  <Checkbox checked={options.includeCalls} onChange={(event) => set('includeCalls', event.target.checked)}>Contract calls</Checkbox>
                  <Checkbox checked={options.includeDeployments} onChange={(event) => set('includeDeployments', event.target.checked)}>Deployments</Checkbox>
                  <Checkbox checked={options.includeFailed} onChange={(event) => set('includeFailed', event.target.checked)}>Failed transactions</Checkbox>
                </Grid>
              </Group>
              {(options.transfers === 'detailed' || options.transfers === 'both') && (
                <Group title="Transfer list">
                  <Row label="Order">
                    <Select value={options.transferSort} onChange={(event) => set('transferSort', event.target.value as ReportOptions['transferSort'])}>
                      <option value="time">Oldest first</option>
                      <option value="timeDesc">Newest first</option>
                      <option value="amount">Biggest first</option>
                    </Select>
                  </Row>
                  <Row label="At most, 0 for no limit">
                    <Input type="number" min={0} className="h-8 text-xs" value={options.maxTransfers} onChange={(event) => set('maxTransfers', Math.max(0, Number(event.target.value) || 0))} />
                  </Row>
                  {checkboxes(TRANSFER_COLUMNS, options.transferColumns, (next) => set('transferColumns', next))}
                </Group>
              )}
            </>
          )}

          {tab === 'aggregation' && fiat.offered?.enabled && (
            <Group title="Amounts in money" hint="An estimate next to token amounts. Values, prices, rates and their sources are fixed in the report.">
              <Checkbox checked={options.fiat} onChange={(event) => set('fiat', event.target.checked)}>Add estimated values</Checkbox>
              {options.fiat && (
                <>
                  <Row label="Currency"><CurrencySelect off={false} value={currency} onChange={(code) => set('fiatCurrency', code)} /></Row>
                  <Checkbox checked={options.fiatToday} onChange={(event) => set('fiatToday', event.target.checked)}>Also at today&apos;s price, in the transfer list and the loss estimate</Checkbox>
                </>
              )}
            </Group>
          )}
          {tab === 'aggregation' && (
            <Group title="Aggregation">
              <Checkbox checked={options.loss} onChange={(event) => set('loss', event.target.checked)}>Loss estimate: net outflow from the chosen addresses, taken as the victims</Checkbox>
              <Checkbox checked={options.totals} onChange={(event) => set('totals', event.target.checked)}>Totals per asset: into, out of and within the set</Checkbox>
              <Checkbox checked={options.byEntity} onChange={(event) => set('byEntity', event.target.checked)}>Received and sent per entity</Checkbox>
              <Checkbox checked={options.entityFlows} onChange={(event) => set('entityFlows', event.target.checked)}>Flows between entities</Checkbox>
              <Checkbox checked={options.counterparties} onChange={(event) => set('counterparties', event.target.checked)}>Biggest outside counterparties</Checkbox>
              {options.counterparties && (
                <Row label="How many counterparties">
                  <Input type="number" min={1} max={500} className="h-8 text-xs" value={options.topN} onChange={(event) => set('topN', Math.min(500, Math.max(1, Number(event.target.value) || 1)))} />
                </Row>
              )}
              <Row label="Activity over time">
                <Select value={options.timeBuckets} onChange={(event) => set('timeBuckets', event.target.value as ReportOptions['timeBuckets'])}>
                  <option value="none">No</option>
                  <option value="day">Per day</option>
                  <option value="week">Per week</option>
                  <option value="month">Per month</option>
                </Select>
              </Row>
            </Group>
          )}

          {tab === 'privacy' && (
            <>
              <Group title="Sections">
                <Grid>
                  <Checkbox checked={options.stats} onChange={(event) => set('stats', event.target.checked)}>Overview</Checkbox>
                  <Checkbox checked={options.labels} onChange={(event) => set('labels', event.target.checked)}>Labels</Checkbox>
                  <Checkbox checked={options.taint} onChange={(event) => set('taint', event.target.checked)}>Taint</Checkbox>
                  <Checkbox checked={options.groups} onChange={(event) => set('groups', event.target.checked)}>Canvas groups</Checkbox>
                </Grid>
                <Row label="Label sources">
                  <Select value={options.labelSources} onChange={(event) => set('labelSources', event.target.value as ReportOptions['labelSources'])}>
                    <option value="all">All</option>
                    <option value="user">Only labels people added</option>
                    <option value="system">Only provider labels</option>
                  </Select>
                </Row>
              </Group>
              <Group title="What counts as sensitive">
                <ul className="m-0 grid gap-1 pl-4 text-xs text-text-secondary">
                  <li>facts of identity fields marked sensitive in registry settings;</li>
                  <li>facts whose key has no field yet;</li>
                  <li>the evidence text behind attributions and facts;</li>
                  <li>values of sensitive fields that link two entities;</li>
                  <li>facts the server already hides from you stay hidden either way.</li>
                </ul>
              </Group>
            </>
          )}
        </div>

        {done && <p className="m-0 text-xs text-text-secondary" role="status">{done}</p>}
        {error && <p className="m-0 text-xs text-critical" role="alert">{error}</p>}
      </div>
    </Modal>
  );
}

function EntityPicker({ entities, value, onChange }: { entities: GraphEntity[]; value: string[] | null; onChange: (ids: string[] | null) => void }) {
  const [filter, setFilter] = useState('');
  if (entities.length === 0) return <p className="m-0 text-[11px] text-text-muted">No entities among the addresses on the canvas.</p>;
  const shown = entities.filter((graph) => graph.entity.name.toLowerCase().includes(filter.trim().toLowerCase()));
  const picked = new Set(value ?? entities.map((graph) => graph.entity.id));
  const toggle = (id: string, on: boolean) => {
    const next = new Set(picked);
    if (on) next.add(id); else next.delete(id);
    onChange(next.size === entities.length ? null : [...next]);
  };
  return (
    <div className="grid gap-1">
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <span className="text-text-secondary">{value === null ? `All ${entities.length} entities` : `${picked.size} of ${entities.length} entities`}</span>
        <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => onChange(null)}>All</Button>
        <Button variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => onChange([])}>None</Button>
        {entities.length > 8 && <Input className="h-7 min-w-0 flex-1 text-xs" placeholder="Filter" value={filter} onChange={(event) => setFilter(event.target.value)} />}
      </div>
      <div className="grid max-h-[180px] grid-cols-2 gap-x-3 overflow-y-auto max-sm:grid-cols-1">
        {shown.map((graph) => (
          <Checkbox key={graph.entity.id} checked={picked.has(graph.entity.id)} onChange={(event) => toggle(graph.entity.id, event.target.checked)}>
            <span className="truncate">{graph.entity.name}</span>
            <span className="text-[10px] text-text-muted">{graph.members.length}</span>
          </Checkbox>
        ))}
      </div>
    </div>
  );
}
