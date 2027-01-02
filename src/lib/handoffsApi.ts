// The Handoffs page's Rust commands (src-tauri/src/handoffs.rs). In a plain browser made-up notes answer.
import { invoke } from "@tauri-apps/api/core";
import { inTauri } from "./api";
import type { HandoffList, HandoffNote, HandoffSources } from "./handoffs";

export type Loaded = HandoffList & { sources: HandoffSources };

let mockSources: HandoffSources = { folders: [], closing: false };
const at = Date.UTC(2027, 0, 2, 9);
let mockNotes: HandoffNote[] = [
  { path: "D:\\Notes\\handoffs\\shop-cart.md", title: "Shop cart: coupons", about: "Coupons work, the totals page is next.", folder: "D:\\Notes\\handoffs", modified: at, done: false, project: "" },
  { path: "D:\\Notes\\handoffs\\photo-import.md", title: "Photo import", about: "Reads the card, names are still wrong.", folder: "D:\\Notes\\handoffs", modified: at - 86_400_000, done: false, project: "" },
  { path: "D:\\Notes\\handoffs\\done\\site-menu.md", title: "Site menu", about: "Finished and live.", folder: "D:\\Notes\\handoffs", modified: at - 5 * 86_400_000, done: true, project: "" },
];
const MOCK_TEXT = `# Shop cart: coupons

Coupons work, the totals page is next.

## Done
- Coupon box under the cart total
- Tests for expired codes

## Still open
1. Show the discount on the **totals page**
2. Decide what happens with two coupons

\`\`\`sh
npm test -- cart
\`\`\`

![chart](https://example.com/chart.png) and [the plan](https://example.com/plan)

<!-- a comment shows as text -->
`;

export const handoffs = {
  load: async (): Promise<Loaded> => {
    if (!inTauri) return { notes: mockNotes.filter((n) => mockSources.folders.includes(n.folder)), more: false, missing: [], sources: mockSources };
    const [sources, list] = await Promise.all([invoke<HandoffSources>("handoffs_sources"), invoke<HandoffList>("handoffs_list")]);
    return { ...list, sources };
  },
  setSources: async (folders: string[], closing: boolean): Promise<void> => {
    if (inTauri) await invoke("handoffs_set_sources", { folders, closing });
    else mockSources = { folders: [...new Set(folders)], closing };
  },
  read: (path: string): Promise<string> => (inTauri ? invoke("handoffs_read", { path }) : Promise.resolve(MOCK_TEXT)),
  done: async (path: string, done: boolean): Promise<void> => {
    if (inTauri) await invoke("handoffs_done", { path, done });
    else mockNotes = mockNotes.map((n) => (n.path === path ? { ...n, done } : n));
  },
  remove: async (path: string): Promise<void> => {
    if (inTauri) await invoke("handoffs_delete", { path });
    else mockNotes = mockNotes.filter((n) => n.path !== path);
  },
};
