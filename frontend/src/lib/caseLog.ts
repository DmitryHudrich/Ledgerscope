import type { LogEntry } from '../api/cases';

export const STATUS_TITLE: Record<string, string> = { new: 'New case', active: 'In progress', paused: 'On hold', closed: 'Closed' };
export const PRIORITY_TITLE: Record<string, string> = { low: 'Low priority', normal: 'Normal priority', high: 'High priority' };

const ACTIONS: Record<string, string> = {
  'case.create': 'opened the case',
  'case.update': 'changed the case',
  'case.delete': 'deleted the case',
  'case.canvas_add': 'added a canvas to the case',
  'case.canvas_remove': 'took a canvas out of the case',
  'case.guest_add': 'let a guest into the case',
  'case.guest_remove': 'removed a guest from the case',
  'case.watch_add': 'started watching addresses',
  'case.watch_remove': 'stopped watching an address',
  'team.risk_rules': 'saved risk rules of the team',
  'comment.create': 'commented',
  'comment.update': 'changed a comment',
  'comment.delete': 'deleted a comment',
  'canvas.create': 'created a canvas',
  'canvas.save': 'saved the canvas',
  'canvas.update': 'changed the canvas',
  'canvas.delete': 'deleted the canvas',
  'canvas.transfer': 'handed a personal canvas to the team',
  'canvas.version_delete': 'deleted a canvas version',
  'access.share': 'gave access to the canvas',
  'access.unshare': 'took away access to the canvas',
  'access.link_create': 'created a public link',
  'access.link_revoke': 'revoked a public link',
  'report.export': 'exported a report',
  'team.create': 'created the team',
  'team.update': 'changed the team',
  'team.delete': 'deleted the team',
  'member.add': 'added a member',
  'member.role': 'changed a role',
  'member.remove': 'removed a member',
  'label.create': 'added a label',
  'label.update': 'changed a label',
  'label.delete': 'deleted a label',
  'label.version_delete': 'deleted a label version',
  'label.batch': 'labeled several addresses',
  'label.bulk': 'changed several labels',
  'entity.create': 'created an entity',
  'entity.update': 'changed an entity',
  'entity.addresses': 'added addresses to an entity',
  'entity.exchange_addresses': 'added known addresses of an exchange',
  'fact.create': 'added a fact',
  'fact.retire': 'removed a fact',
  'relation.create': 'added a relation',
  'relation.retire': 'removed a relation',
  'attribution.create': 'attributed an address',
  'attribution.retire': 'removed an attribution',
  'cluster.create': 'created a cluster',
  'cluster.add': 'added addresses to a cluster',
  'cluster.merge': 'merged clusters',
  'cluster.split': 'split a cluster',
  'cluster.revert': 'reverted a cluster change',
};

const FIELDS: Record<string, string> = {
  title: 'Title',
  name: 'Name',
  description: 'Description',
  status: 'Status',
  priority: 'Priority',
  resolution: 'Outcome',
  assignee: 'Responsible',
  due_on: 'Due date',
  body: 'Text',
  check: 'Question',
  address: 'Address',
  tx_hash: 'Transaction',
  value: 'Label',
  note: 'Note',
  source_name: 'Source',
  role: 'Role',
  access: 'Access',
  entity: 'Entity',
  method: 'Method',
  evidence: 'Evidence',
  field: 'Field',
  from: 'From',
  to: 'To',
  kind: 'Kind',
  risk: 'Risk',
  aliases: 'Aliases',
  jurisdiction: 'Jurisdiction',
  website: 'Website',
  size: 'Addresses',
  opening: 'Opens at',
};

const WORDS: Record<string, Record<string, string>> = {
  status: STATUS_TITLE,
  priority: PRIORITY_TITLE,
  check: { open: 'To check', resolved: 'Resolved' },
  role: { owner: 'Owner', admin: 'Admin', editor: 'Editor', viewer: 'Viewer' },
  access: { view: 'View only', edit: 'Can edit' },
};

const LONGEST = 200;

export interface LogValue {
  text: string;
  word: boolean;
}

export interface LogDetail {
  field: string;
  before: LogValue | null;
  after: LogValue | null;
}

export function actionTitle(action: string): string {
  return ACTIONS[action] ?? action;
}

function shown(field: string, value: unknown): LogValue | null {
  if (value === null || value === undefined || value === '' || (Array.isArray(value) && value.length === 0)) return null;
  const word = typeof value === 'string' ? WORDS[field]?.[value] : undefined;
  if (word) return { text: word, word: true };
  const text = Array.isArray(value) ? value.join(', ') : String(value);
  return { text: text.length > LONGEST ? `${text.slice(0, LONGEST)}…` : text, word: false };
}

export function logDetails(entry: LogEntry): LogDetail[] {
  const details: LogDetail[] = [];
  for (const [field, [before, after]] of Object.entries(entry.details.changes ?? {})) {
    if (FIELDS[field]) details.push({ field: FIELDS[field], before: shown(field, before), after: shown(field, after) });
  }
  for (const [field, value] of Object.entries(entry.details.fields ?? {})) {
    const after = shown(field, value);
    if (FIELDS[field] && after && after.text !== entry.title) details.push({ field: FIELDS[field], before: null, after });
  }
  for (const field of ['role', 'access'] as const) {
    const after = shown(field, entry.details[field]);
    if (after) details.push({ field: FIELDS[field], before: null, after });
  }
  const count = entry.details.count ?? entry.details.attributed;
  if (count !== undefined) details.push({ field: 'Addresses', before: null, after: { text: String(count), word: false } });
  return details;
}
