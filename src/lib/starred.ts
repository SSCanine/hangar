// Starred chats: the ones you keep on top, on the Chats page and in the side panel. Kept in Hangar's
// saved settings, under the session id (it survives a stop), or the job id of a chat without one yet.
type Keyed = { id: string; session_id: string };

export const isStarred = (stars: string[], c: Keyed): boolean => (!!c.session_id && stars.includes(c.session_id)) || stars.includes(c.id);

export function withStar(stars: string[], c: Keyed, on: boolean): string[] {
  const rest = stars.filter((k) => k !== c.id && k !== c.session_id);
  return on ? [...rest, c.session_id || c.id] : rest;
}

/** A chat that went on under a new id takes its star along. */
export const carryStar = (stars: string[], from: Keyed, to: Keyed): string[] => (isStarred(stars, from) ? withStar(withStar(stars, from, false), to, true) : stars);

/** Sorts starred chats first. 0 = this doesn't decide. */
export const starFirst = (stars: string[]) => (a: Keyed, b: Keyed): number => Number(isStarred(stars, b)) - Number(isStarred(stars, a));
