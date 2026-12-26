import { useCallback, useEffect, useRef, useState } from 'react';

import { teamApi, type CanvasInfo, type Me } from '../api/account';
import { caseApi, type CaseComment, type CaseInfo, type SharedAddress } from '../api/cases';
import { errorText } from '../components/Modal';

export interface CaseData {
  info: CaseInfo;
  canvases: CanvasInfo[];
  comments: CaseComment[];
  shared: Map<string, string[]>;
  people: Array<{ id: string; name: string }>;
}

export interface OpenCase {
  id: string | null;
  data: CaseData | null;
  error: string | null;
  revision: number;
  pick: (id: string | null) => void;
  reload: () => Promise<void>;
}

function byAddress(shared: SharedAddress[]): Map<string, string[]> {
  return new Map(shared.map((item) => [item.address, item.canvas_ids]));
}

export function useCase(me: Me | null, canvas: CanvasInfo | null): OpenCase {
  const [id, setId] = useState<string | null>(null);
  const [data, setData] = useState<CaseData | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const wanted = useRef<string | null>(null);
  const turn = useRef(0);
  const userId = me?.user.id ?? null;
  const userName = me?.user.name ?? '';
  const canvasCase = canvas?.case_id ?? null;

  const pick = useCallback((next: string | null) => {
    if (wanted.current === next) return;
    wanted.current = next;
    setId(next);
    setData(null);
    setError(null);
  }, []);

  const reload = useCallback(async () => {
    const target = wanted.current;
    if (!target || !userId) return;
    turn.current += 1;
    const mine = turn.current;
    try {
      const info = await caseApi.open(target);
      const [canvases, comments, shared, people] = await Promise.all([
        caseApi.canvases(target),
        caseApi.comments(target),
        caseApi.shared(target),
        info.owner.kind === 'team' && !info.guest
          ? teamApi.detail(info.owner.id).then((team) => team.members.map((member) => ({ id: member.user.id, name: member.user.name })))
          : Promise.resolve([{ id: userId, name: userName }]),
      ]);
      if (wanted.current !== target || turn.current !== mine) return;
      const known = info.guest
        ? [...new Map([...people, ...comments.map((comment) => ({ id: comment.author_id, name: comment.author_name }))].map((person) => [person.id, person])).values()]
        : people;
      setData({ info, canvases, comments, shared: byAddress(shared), people: known });
      setError(null);
      setRevision((current) => current + 1);
    } catch (cause) {
      if (wanted.current === target && turn.current === mine) setError(errorText(cause));
    }
  }, [userId, userName]);

  useEffect(() => {
    if (!userId) pick(null);
  }, [pick, userId]);

  useEffect(() => {
    if (canvasCase) pick(canvasCase);
  }, [canvas?.id, canvasCase, pick]);

  useEffect(() => {
    void reload();
  }, [canvas?.id, canvas?.version, id, reload]);

  return { id, data, error, revision, pick, reload };
}
