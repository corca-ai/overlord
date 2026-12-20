import type { InspectPick } from './html-inspect';

const HEADING_RE = /^H([1-6])$/;
const MAX_HEADING_LEN = 48;

function clipHeading(raw: string): string {
  const collapsed = raw.replace(/\s+/g, ' ').trim();
  return collapsed.length > MAX_HEADING_LEN ? `${collapsed.slice(0, MAX_HEADING_LEN - 1)}…` : collapsed;
}

function headingLabel(el: Element): string | null {
  const match = HEADING_RE.exec(el.tagName);
  if (!match) return null;
  const text = clipHeading(el.textContent ?? '');
  if (!text) return null;
  return `${'#'.repeat(Number(match[1]))} ${text}`;
}

function nearestHeading(el: Element, root: Element): string | null {
  let top: Element | null = el;
  while (top && top.parentElement && top.parentElement !== root) {
    top = top.parentElement;
  }
  if (!top || top === root) return null;
  if (HEADING_RE.test(top.tagName)) return headingLabel(top);
  let prev = top.previousElementSibling;
  while (prev) {
    const label = headingLabel(prev);
    if (label) return label;
    prev = prev.previousElementSibling;
  }
  return null;
}

function segmentOf(el: Element): string {
  const tag = el.tagName.toLowerCase();
  const parent = el.parentElement;
  if (!parent) return tag;
  const siblings = [...parent.children].filter((c) => c.tagName === el.tagName);
  return siblings.length > 1 ? `${tag}:nth-of-type(${siblings.indexOf(el) + 1})` : tag;
}

/** Builds a readable selector for a Markdown DOM element, prefixed with its nearest heading section. */
export function markdownElementSelector(el: Element, root: Element): string {
  if (el.parentElement === root && HEADING_RE.test(el.tagName)) {
    return headingLabel(el) ?? segmentOf(el);
  }
  const parts: string[] = [];
  let cur: Element | null = el;
  while (cur && cur !== root && parts.length < 5) {
    if (!(cur.tagName === 'DIV' && cur.classList.contains('table'))) {
      parts.unshift(segmentOf(cur));
    }
    cur = cur.parentElement;
  }
  const domPath = parts.join(' > ') || el.tagName.toLowerCase();
  const section = nearestHeading(el, root);
  return section ? `${section} > ${domPath}` : domPath;
}

function normalizeTarget(raw: EventTarget | null, root: Element): Element | null {
  if (!(raw instanceof Element) || !root.contains(raw) || raw === root) return null;
  const rich = raw.closest('.md-mermaid, .md-math-block, .md-math-inline');
  if (rich && root.contains(rich)) return rich;
  return raw;
}

function extractText(el: Element): string {
  if (el instanceof HTMLImageElement) return el.alt || el.getAttribute('src') || '';
  const text = (el instanceof HTMLElement ? el.innerText : el.textContent) ?? '';
  return text.slice(0, 200);
}

function positionOverlay(box: HTMLDivElement, tip: HTMLDivElement, el: Element, root: Element): void {
  const r = el.getBoundingClientRect();
  box.style.left = `${r.left}px`;
  box.style.top = `${r.top}px`;
  box.style.width = `${r.width}px`;
  box.style.height = `${r.height}px`;
  box.style.display = 'block';
  tip.textContent = markdownElementSelector(el, root);
  const top = r.top > 28 ? r.top - 26 : Math.min(window.innerHeight - 26, r.bottom + 4);
  tip.style.left = `${Math.max(4, Math.min(window.innerWidth - 180, r.left))}px`;
  tip.style.top = `${top}px`;
  tip.style.display = 'block';
}

function createOverlay(): { box: HTMLDivElement; tip: HTMLDivElement; remove: () => void } {
  const box = document.createElement('div');
  const tip = document.createElement('div');
  box.className = 'md-inspect-box';
  tip.className = 'md-inspect-tip';
  document.body.append(box, tip);
  return {
    box,
    tip,
    remove() {
      box.remove();
      tip.remove();
    },
  };
}

function pickFromEvent(e: MouseEvent, root: Element, fallback: Element | null): InspectPick | null {
  const target = normalizeTarget(e.target, root) ?? fallback;
  if (!target) return null;
  e.preventDefault();
  e.stopPropagation();
  e.stopImmediatePropagation();
  return {
    selector: markdownElementSelector(target, root),
    tag: target.tagName.toLowerCase(),
    text: extractText(target),
  };
}

export function attachMarkdownInspect(root: HTMLElement, onPick: (pick: InspectPick) => void): () => void {
  const overlay = createOverlay();
  root.classList.add('md-inspecting');
  let current: Element | null = null;
  const onMove = (e: PointerEvent): void => {
    const target = normalizeTarget(e.target, root);
    if (!target) return;
    current = target;
    positionOverlay(overlay.box, overlay.tip, target, root);
  };
  const onScroll = (): void => {
    if (current) positionOverlay(overlay.box, overlay.tip, current, root);
  };
  const onClick = (e: MouseEvent): void => {
    const pick = pickFromEvent(e, root, current);
    if (pick) onPick(pick);
  };
  root.addEventListener('pointermove', onMove, true);
  root.addEventListener('click', onClick, true);
  window.addEventListener('scroll', onScroll, { capture: true, passive: true });
  return () => {
    root.classList.remove('md-inspecting');
    root.removeEventListener('pointermove', onMove, true);
    root.removeEventListener('click', onClick, true);
    window.removeEventListener('scroll', onScroll, true);
    overlay.remove();
  };
}
