(touch, W) => {
  const out = [], D = document.documentElement;
  const add = (kind, list, say) => { for (const e of list.slice(0, 4)) out.push(say(e)); if (list.length > 4) out.push(`${kind}: ${list.length - 4} more like this`); };
  const name = (e) => {
    const t = (e.innerText || e.value || e.getAttribute("aria-label") || e.alt || "").trim().replace(/\s+/g, " ").slice(0, 40);
    return `<${e.tagName.toLowerCase()}${e.id ? "#" + e.id : e.classList.length ? "." + [...e.classList].slice(0, 2).join(".") : ""}>${t ? ` "${t}"` : ""}`.slice(0, 120);
  };
  const box = (e) => e.getBoundingClientRect();
  const all = [...document.body.querySelectorAll("*")].slice(0, 6000).filter((e) => {
    const b = box(e), s = getComputedStyle(e);
    return b.width > 1 && b.height > 1 && s.visibility !== "hidden" && s.opacity !== "0";
  });
  if (D.scrollWidth > W + 1) {
    out.push(`the page is ${D.scrollWidth} px wide on a ${W} px screen, so it scrolls sideways`);
    const wide = all.filter((e) => box(e).right > W + 1 && ![...e.children].some((c) => box(c).right > W + 1));
    add("too wide", wide, (e) => `sticks out ${Math.round(box(e).right - W)} px on the right: ${name(e)}`);
  }
  const ownText = (e) => [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim());
  const cut = all.filter((e) => ownText(e) && (e.scrollWidth > e.clientWidth + 2 || e.scrollHeight > e.clientHeight + 4) && /hidden|clip/.test(getComputedStyle(e).overflow) && e.clientWidth);
  add("cut-off text", cut, (e) => `text is cut off${getComputedStyle(e).textOverflow === "ellipsis" ? " with …" : ""}: ${name(e)}`);
  const press = all.filter((e) => e.matches("button, select, input:not([type=hidden]), [role=button], a[href]"));
  const spill = press.filter((e) => e.matches("button, [role=button]") && !cut.includes(e) && e.scrollWidth > e.clientWidth + 2);
  add("too long for its button", spill, (e) => `the text doesn't fit its button: ${name(e)}`);
  const over = [];
  for (let i = 0; i < press.length && i < 300; i++) for (let j = i + 1; j < press.length && j < 300; j++) {
    const a = press[i], b = press[j];
    if (a.contains(b) || b.contains(a) || getComputedStyle(a).position === "fixed" || getComputedStyle(b).position === "fixed") continue;
    const p = box(a), q = box(b), x = Math.min(p.right, q.right) - Math.max(p.left, q.left), y = Math.min(p.bottom, q.bottom) - Math.max(p.top, q.top);
    if (x > 3 && y > 3) over.push([a, b]);
  }
  add("overlap", over, ([a, b]) => `${name(a)} and ${name(b)} overlap`);
  if (touch) {
    const small = press.filter((e) => (box(e).width < 24 || box(e).height < 24) && !(e.matches("a") && getComputedStyle(e).display === "inline"));
    add("small", small, (e) => `hard to tap, ${Math.round(box(e).width)} x ${Math.round(box(e).height)} px (24 x 24 at least): ${name(e)}`);
  }
  add("tiny text", all.filter((e) => ownText(e) && parseFloat(getComputedStyle(e).fontSize) < 10), (e) => `text is only ${getComputedStyle(e).fontSize}: ${name(e)}`);
  add("picture", [...document.images].filter((e) => e.complete && !e.naturalWidth && e.getAttribute("src")), (e) => `picture didn't load: ${(e.getAttribute("src") || "").slice(0, 100)}`);
  return out;
}
