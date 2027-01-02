// The "Share with" row of New chat: start a chat together with Crew friends.
import { Users } from "lucide-react";
import { useEffect, useState } from "react";
import { crew, type CrewPeer } from "../lib/crew";
import { PeerPicker } from "./crewUi";

/** Nobody is picked to begin with, and a pick isn't remembered: every new chat is yours alone unless
 * you say otherwise. Going away takes the pick with it, so it never counts unseen. Not drawn while Crew is off or nobody is paired. */
export function ShareNew({ chosen, onChange, busy }: { chosen: string[]; busy: boolean; onChange: (peers: string[]) => void }) {
  const [peers, setPeers] = useState<CrewPeer[]>([]);
  useEffect(() => {
    let alive = true;
    void Promise.all([crew.status(), crew.peers()])
      .then(([s, p]) => alive && setPeers(s?.enabled ? (p ?? []).filter((x) => x.confirmed) : []))
      .catch(() => {});
    return () => {
      alive = false;
      onChange([]);
    };
  }, [onChange]);
  if (!peers.length) return null;
  return (
    <fieldset disabled={busy} aria-label="Share with Crew" className={busy ? "opacity-50" : undefined}>
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-faint inline-flex items-center gap-1.5">
          <Users size={14} /> Share with
        </span>
        <PeerPicker peers={peers} chosen={chosen} onChange={onChange} />
      </div>
      {chosen.length > 0 && <p className="mt-1.5 text-[12.5px] text-dim">They see this chat from your first message on. What they suggest waits for your OK before the assistant sees it.</p>}
    </fieldset>
  );
}
