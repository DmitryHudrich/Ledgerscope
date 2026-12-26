import { useEffect, useMemo, useState } from 'react';

import type { Me } from '../api/account';
import { riskApi, type RiskFeed } from '../api/risk';
import type { Exposure, GraphEdge, RiskLevel, RiskMark, RiskRule, RuleSet, TaintInfo, TraceRisk } from '../api/types';
import { taintAssetKey } from '../graph/model';
import { formatCount, formatUnits, parseWei, shortAddress } from '../lib/format';
import { addressName } from '../lib/labelDisplay';
import { KNOWN_CATEGORIES, METHOD_TITLE, RISK_TITLE, RISK_TONE, assetsOf, categoryTitle, directionTitle, listingMoment, pathTo, percent, shareBps } from '../lib/risk';
import { FormError, errorText } from './Modal';
import { Select } from './registry/common';
import { Button, Input, PanelSection, PanelTitle, cx } from './ui';
import { Watches } from './Watches';

interface Props {
  taint: TaintInfo | null;
  edges: GraphEdge[];
  me: Me | null;
  chainId: number | null;
  selected: string[];
  onHighlight: (ids: string[]) => void;
}

const RISKS: RiskLevel[] = ['none', 'low', 'medium', 'high', 'severe'];
const SHOWN_ROWS = 40;
const table = 'w-full border-collapse text-[11px] [&_td]:border-t [&_td]:border-hairline [&_td]:py-1 [&_th]:pb-1 [&_th]:text-left [&_th]:text-[10px] [&_th]:font-medium [&_th]:uppercase [&_th]:text-text-muted [&_.num]:text-right [&_.num]:tabular-nums';

export function RiskPanel({ taint, edges, me, chainId, selected, onHighlight }: Props) {
  const risk = taint?.risk ?? null;
  const assets = useMemo(() => assetsOf(edges), [edges]);
  const amount = (exposure: { asset: Exposure['asset'] }, raw: string) => {
    const key = taintAssetKey(exposure.asset).toLowerCase();
    const info = assets.get(key);
    return `${formatUnits(parseWei(raw), info?.decimals ?? null)} ${info?.symbol ?? shortAddress(key)}`;
  };

  return (
    <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain">
      {taint && risk
        ? <Report taint={taint} risk={risk} amount={amount} onHighlight={onHighlight} />
        : (
          <p className="m-0 p-4 text-xs leading-relaxed text-text-muted">
            {taint
              ? 'This trace was made before exposure was counted. Trace the address again to see it.'
              : 'Trace the funds of an address to see which services and risks they lead to.'}
          </p>
        )}
      {me && <Rules key={risk?.rule_set.id ?? 'standard'} me={me} />}
      {me && (
        <PanelSection>
          <PanelTitle>My watched addresses</PanelTitle>
          <Watches caseId={null} chainId={chainId} selected={selected} editable />
        </PanelSection>
      )}
      <Feeds />
    </div>
  );
}

type Amount = (exposure: { asset: Exposure['asset'] }, raw: string) => string;

function Report({ taint, risk, amount, onHighlight }: { taint: TaintInfo; risk: TraceRisk; amount: Amount; onHighlight: (ids: string[]) => void }) {
  const marks = useMemo(() => new Map(risk.marks.map((item) => [item.address.toLowerCase(), item.marks])), [risk.marks]);
  const show = (addresses: string[], direction: 'forward' | 'backward') =>
    onHighlight([...new Set(addresses.flatMap((address) => pathTo(taint, risk.seeds, address, direction)))]);
  const untraced = risk.exposures.some((exposure) => parseWei(exposure.unattributed) > 0n);

  return (
    <>
      <PanelSection>
        <PanelTitle>Risk findings</PanelTitle>
        <p className="m-0 text-[11px] text-text-muted">
          <span data-no-i18n>{risk.seeds.slice(0, 3).map((seed) => addressName(seed, 7, 4)).join(', ')}{risk.seeds.length > 3 ? ` +${risk.seeds.length - 3}` : ''}</span>
          <span> · </span><span>{METHOD_TITLE[risk.method]}</span>
          <span> · </span><span>rules</span> <span data-no-i18n>{risk.rule_set.name} v{risk.rule_set.version}</span>
        </p>
        {(risk.unopened.length > 0 || risk.gapped) && (
          <p className="m-0 mt-2 border-l-2 border-series-focus pl-2 text-[11px] text-text-secondary">
            {risk.unopened.length > 0
              ? 'The balances before the block range are not known for some addresses, so the shares are an upper limit.'
              : 'The block range has gaps, so the shares may be off.'}
          </p>
        )}
        {risk.verdicts.length === 0 && (
          <p className="m-0 mt-2 text-xs text-text-secondary">
            {untraced
              ? 'No rule fired, but part of the funds is not traced. This does not mean the funds are clean.'
              : 'No rule fired within these hops and this block range.'}
          </p>
        )}
        <ul className="m-0 mt-2 grid list-none gap-2 p-0">
          {risk.verdicts.map((verdict) => (
            <li key={`${verdict.rule}:${verdict.direction}:${taintAssetKey(verdict.asset)}`} className="grid gap-0.5 rounded-ui-sm border border-hairline px-2 py-1.5 text-[11px]">
              <div className="flex items-start gap-1.5">
                <span className={cx('font-medium', RISK_TONE[verdict.risk])}>{RISK_TITLE[verdict.risk]}</span>
                <span className="flex-1" />
                <Button className="h-5 px-1.5 text-[11px]" onClick={() => show(verdict.addresses, verdict.direction)}>Show path</Button>
              </div>
              <span className="text-text-primary">{verdict.title}</span>
              <span className="text-text-secondary">
                <span data-no-i18n>{amount(verdict, verdict.amount)} · {percent(verdict.share_bps)}</span>
                {verdict.nearest !== null && <><span> · </span><span>{verdict.nearest <= 1 ? 'directly' : `nearest in ${verdict.nearest} hops`}</span></>}
                <span> · </span><span>{directionTitle(verdict.direction)}</span>
              </span>
              {verdict.grounds.slice(0, 4).map((mark, index) => <Ground key={index} mark={mark} />)}
            </li>
          ))}
        </ul>
      </PanelSection>
      {risk.exposures.map((exposure) => (
        <ExposureTable
          key={`${exposure.direction}:${taintAssetKey(exposure.asset)}`}
          exposure={exposure}
          others={risk.compared.filter((other) => other.direction === exposure.direction && taintAssetKey(other.asset) === taintAssetKey(exposure.asset))}
          marks={marks}
          amount={amount}
          onShow={(addresses) => show(addresses, exposure.direction)}
        />
      ))}
    </>
  );
}

function Ground({ mark, first = null, last = null }: { mark: RiskMark; first?: number | null; last?: number | null }) {
  const moment = listingMoment(mark, first, last);
  return (
    <span className="text-[10px] text-text-muted" title={mark.note || undefined}>
      <span data-no-i18n>{mark.name || mark.category}</span>
      <span data-no-i18n> · {mark.source.kind}:{mark.source.name}</span>
      {moment && <><span> · </span><span>{moment}</span></>}
    </span>
  );
}

function ExposureTable({ exposure, others, marks, amount, onShow }: {
  exposure: Exposure;
  others: Exposure[];
  marks: Map<string, RiskMark[]>;
  amount: Amount;
  onShow: (addresses: string[]) => void;
}) {
  const [open, setOpen] = useState<string | null>(null);
  const lead = (address: string) => {
    const known = marks.get(address.toLowerCase()) ?? [];
    return [...known].sort((a, b) =>
      Number(b.until === null) - Number(a.until === null)
      || RISKS.indexOf(b.risk) - RISKS.indexOf(a.risk)
      || b.confidence - a.confidence
      || a.category.localeCompare(b.category))[0];
  };
  const rowsOf = (category: string) => exposure.rows.filter((row) => (lead(row.address)?.category ?? 'unlabeled') === category);
  const rest = parseWei(exposure.unattributed);

  return (
    <PanelSection>
      <PanelTitle>{directionTitle(exposure.direction)}</PanelTitle>
      <p className="m-0 mb-2 text-xs"><span>Total</span> <span data-no-i18n>{amount(exposure, exposure.total)}</span></p>
      <table className={table}>
        <thead>
          <tr>
            <th>Category</th>
            <th className="num">Share</th>
            {others.map((other) => <th key={other.method} className="num">{METHOD_TITLE[other.method]}</th>)}
            <th className="num">Amount</th>
            <th className="num">Hops</th>
          </tr>
        </thead>
        <tbody>
          {exposure.categories.map((share) => {
            const rows = open === share.category ? rowsOf(share.category) : [];
            return [
              <tr
                key={share.category}
                className="cursor-pointer hover:bg-[color-mix(in_srgb,var(--accent)_6%,transparent)]"
                aria-expanded={open === share.category}
                onClick={() => setOpen(open === share.category ? null : share.category)}
              >
                <td className={RISK_TONE[share.risk]}><span>{categoryTitle(share.category)}</span> <span className="text-text-muted" data-no-i18n>{share.addresses}</span></td>
                <td className="num">{percent(share.share_bps)}</td>
                {others.map((other) => <td key={other.method} className="num">{percent(other.categories.find((item) => item.category === share.category)?.share_bps ?? 0)}</td>)}
                <td className="num" data-no-i18n>{amount(exposure, share.amount)}</td>
                <td className="num">{share.nearest ?? '—'}</td>
              </tr>,
              ...rows.slice(0, SHOWN_ROWS).map((row) => {
                const mark = lead(row.address);
                return (
                  <tr key={`${share.category}:${row.address}:${row.standing}`} className="cursor-pointer bg-[color-mix(in_srgb,var(--text-primary)_3%,transparent)]" onClick={() => onShow([row.address])}>
                    <td colSpan={2 + others.length}>
                      <span className="block font-mono-ui" data-no-i18n>{addressName(row.address, 8, 5)}</span>
                      {row.standing === 'held' && <span className="block text-[10px] text-text-muted">still held there</span>}
                      {row.standing === 'opening' && <span className="block text-[10px] text-text-muted">from a balance older than the block range</span>}
                      {mark && <Ground mark={mark} first={row.first} last={row.last} />}
                    </td>
                    <td className="num" data-no-i18n>{amount(exposure, row.amount)}</td>
                    <td className="num">{row.hops ?? '—'}</td>
                  </tr>
                );
              }),
              rows.length > SHOWN_ROWS && (
                <tr key={`${share.category}:more`}><td colSpan={4 + others.length} className="text-text-muted">{`${formatCount(rows.length - SHOWN_ROWS)} more addresses`}</td></tr>
              ),
            ];
          })}
          {rest > 0n && (
            <tr>
              <td className="text-text-secondary">Not traced</td>
              <td className="num">{percent(shareBps(exposure.unattributed, exposure.total))}</td>
              {others.map((other) => <td key={other.method} className="num">{percent(shareBps(other.unattributed, other.total))}</td>)}
              <td className="num" data-no-i18n>{amount(exposure, exposure.unattributed)}</td>
              <td className="num">—</td>
            </tr>
          )}
        </tbody>
      </table>
    </PanelSection>
  );
}

const NEW_RULE: RiskRule = { id: '', title: '', categories: [], min_risk: null, direction: 'any', max_hops: null, min_share_bps: 0, verdict: 'high' };

function Rules({ me }: { me: Me }) {
  const [open, setOpen] = useState(false);
  const [sets, setSets] = useState<RuleSet[]>([]);
  const [picked, setPicked] = useState('');
  const [rules, setRules] = useState<RiskRule[]>([]);
  const [name, setName] = useState('');
  const [team, setTeam] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);

  const load = (set: RuleSet) => {
    setPicked(set.id ?? '');
    setRules(set.rules);
    setName(set.id ? set.name : '');
    setTeam(set.owner?.kind === 'team' ? set.owner.id : '');
  };

  useEffect(() => {
    if (!open || sets.length > 0) return;
    let alive = true;
    riskApi.ruleSets()
      .then((found) => {
        if (!alive) return;
        setSets(found);
        if (found[0]) load(found[0]);
      })
      .catch((cause) => alive && setError(errorText(cause)));
    return () => {
      alive = false;
    };
  }, [open, sets.length]);

  const change = (index: number, next: Partial<RiskRule>) => {
    setSaved(null);
    setRules((current) => current.map((rule, at) => (at === index ? { ...rule, ...next } : rule)));
  };
  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      const made = await riskApi.saveRules(team || null, name.trim(), rules);
      const found = await riskApi.ruleSets();
      setSets(found);
      load(made);
      setSaved(`${made.name} v${made.version}`);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <PanelSection>
      <Button variant="ghost" className="h-7 px-1.5 text-xs" aria-expanded={open} onClick={() => setOpen(!open)}>Risk rules</Button>
      {open && (
        <div className="mt-2 grid gap-2">
          <p className="m-0 text-[11px] text-text-muted">Every save makes a new version; earlier traces keep the version they were judged by. Pick the rules when you start a trace.</p>
          <Select aria-label="Rule set" value={picked} onChange={(event) => {
            const set = sets.find((item) => (item.id ?? '') === event.target.value);
            if (set) load(set);
          }}>
            {sets.map((set) => <option key={set.id ?? ''} value={set.id ?? ''} data-no-i18n>{set.name} v{set.version}</option>)}
          </Select>
          {rules.map((rule, index) => (
            <div key={index} className="grid gap-1.5 rounded-ui-sm border border-hairline p-2">
              <Input aria-label="Rule title" placeholder="What the rule says" value={rule.title} onChange={(event) => change(index, { title: event.target.value })} />
              <Input
                aria-label="Categories"
                placeholder="Categories, comma separated; empty means any"
                title={KNOWN_CATEGORIES.join(', ')}
                defaultValue={rule.categories.join(', ')}
                key={`${picked}:${index}:${rules.length}`}
                onBlur={(event) => change(index, { categories: event.target.value.split(',').map((slug) => slug.trim()).filter(Boolean) })}
              />
              <div className="grid grid-cols-2 gap-1.5">
                <label className="grid gap-0.5 text-[10px] text-text-muted">At most this many hops
                  <Input type="number" min={0} value={rule.max_hops ?? ''} onChange={(event) => change(index, { max_hops: event.target.value === '' ? null : Math.max(0, Math.round(Number(event.target.value))) })} />
                </label>
                <label className="grid gap-0.5 text-[10px] text-text-muted">At least this share, %
                  <Input type="number" min={0} max={100} step={0.1} value={rule.min_share_bps / 100} onChange={(event) => change(index, { min_share_bps: Math.round(Math.min(Math.max(Number(event.target.value) || 0, 0), 100) * 100) })} />
                </label>
                <Select aria-label="Direction" value={rule.direction} onChange={(event) => change(index, { direction: event.target.value as RiskRule['direction'] })}>
                  <option value="any">Both ways</option>
                  <option value="forward">Where the funds went</option>
                  <option value="backward">Where the funds came from</option>
                </Select>
                <Select aria-label="Verdict" value={rule.verdict} onChange={(event) => change(index, { verdict: event.target.value as RiskLevel })}>
                  {RISKS.map((level) => <option key={level} value={level}>{RISK_TITLE[level]}</option>)}
                </Select>
              </div>
              <Button variant="ghost" className="h-6 justify-self-start px-1.5 text-[11px]" onClick={() => setRules((current) => current.filter((_, at) => at !== index))}>Remove rule</Button>
            </div>
          ))}
          <Button className="h-7 justify-self-start px-2 text-xs" onClick={() => setRules((current) => [...current, { ...NEW_RULE, id: `rule_${Date.now().toString(36)}` }])}>Add rule</Button>
          <div className="flex gap-1.5">
            <Input className="min-w-0 flex-1" placeholder="Name of the rule set" value={name} onChange={(event) => setName(event.target.value)} />
            <Select aria-label="Whose rules" value={team} onChange={(event) => setTeam(event.target.value)}>
              <option value="">Personal</option>
              {me.teams.filter((item) => item.role !== 'viewer').map((item) => <option key={item.id} value={item.id} data-no-i18n>{item.name}</option>)}
            </Select>
          </div>
          <Button variant="primary" disabled={busy || !name.trim() || rules.length === 0} onClick={() => void save()}>Save a new version</Button>
          {saved && <p className="m-0 text-[11px] text-good"><span>Saved</span> <span data-no-i18n>{saved}</span></p>}
          <FormError message={error} />
        </div>
      )}
      {!open && <FormError message={error} />}
    </PanelSection>
  );
}

const FEED_TITLE: Record<string, string> = {
  ofac_sdn: 'OFAC sanctions list',
  usdt_blacklist_tron: 'USDT freezes on Tron',
  issuer_blacklists_ethereum: 'USDT and USDC freezes on Ethereum',
};

function Feeds() {
  const [feeds, setFeeds] = useState<RiskFeed[] | null>(null);
  useEffect(() => {
    let alive = true;
    riskApi.feeds().then((found) => alive && setFeeds(found)).catch(() => alive && setFeeds([]));
    return () => {
      alive = false;
    };
  }, []);
  if (!feeds) return null;
  return (
    <PanelSection className="border-b-0">
      <PanelTitle>Lists behind the marks</PanelTitle>
      {feeds.length === 0 && <p className="m-0 text-[11px] text-text-muted">No sanctions or freeze list has been read yet, so such addresses are not marked.</p>}
      {feeds.map((feed) => (
        <div key={feed.name} className="mb-1 text-[11px]">
          <span>{FEED_TITLE[feed.name] ?? feed.name}</span>
          <span className="text-text-muted" data-no-i18n> · {formatCount(feed.entries)}{feed.edition && ` · ${feed.edition}`}{feed.refreshed_at && ` · ${new Date(feed.refreshed_at).toLocaleString()}`}</span>
          {feed.error && <span className="block text-critical" data-no-i18n>{feed.error}</span>}
        </div>
      ))}
    </PanelSection>
  );
}
