// VALORANT match details of a clip (see crates/service/src/valorant.rs).

export interface MatchPlayer {
  agent: string;
  you: boolean;
  ally: boolean;
  kills: number;
  deaths: number;
  assists: number;
  score: number;
  acs: number | null;
}

export interface MatchInfo {
  id: string;
  map: string;
  mode: string;
  result: "won" | "lost" | "draw" | null;
  score: [number, number] | null;
  exact: boolean;
  players: MatchPlayer[];
  /** Where the match begins in the clip, in milliseconds. */
  from: number;
}

export interface MatchEvent {
  t: number;
  kind: "kill" | "death" | "assist";
  agent: string;
  how: string;
  round: number | null;
  match: number;
}

export interface MatchReply {
  state: "off" | "ready" | "none" | "looking" | "waiting";
  problem?: string | null;
  data?: { matches: MatchInfo[]; events: MatchEvent[] };
}

export interface Marker {
  t: number;
  kind: MatchEvent["kind"];
  events: MatchEvent[];
}

/** Timeline markers. Events of one kind closer together than `gap` ms share a marker. */
export function markers(events: MatchEvent[], gap: number): Marker[] {
  const out: Marker[] = [];
  const last: Partial<Record<MatchEvent["kind"], Marker>> = {};
  for (const e of events) {
    const m = last[e.kind];
    if (m && e.t - m.t < gap) m.events.push(e);
    else out.push((last[e.kind] = { t: e.t, kind: e.kind, events: [e] }));
  }
  return out;
}

export function eventText(e: MatchEvent): string {
  const who = e.agent || "an enemy";
  const what = e.kind === "kill" ? `Killed ${who}` : e.kind === "assist" ? `Assist on ${who}` : e.agent ? `Killed by ${who}` : "Died";
  return e.how ? `${what} · ${e.how}` : what;
}

/** The match being played at a moment of the clip (long recordings can hold several). */
export function matchAt(matches: MatchInfo[], ms: number): number {
  let at = 0;
  matches.forEach((m, i) => {
    if (m.from <= ms) at = i;
  });
  return at;
}

export const resultText = (m: MatchInfo) => {
  const word = m.result === "won" ? "Won" : m.result === "lost" ? "Lost" : m.result === "draw" ? "Draw" : "";
  return m.score && word ? `${word} ${m.score[0]}–${m.score[1]}` : word;
};
