export interface InspectPick {
  selector: string;
  tag: string;
  text: string;
}

const MAX_TEXT_LEN = 100;

/** Returns `path` relative to `cwd` when inside it, otherwise returns `path` unchanged. */
export function relativePath(path: string, cwd: string): string {
  if (!path) return '';
  if (!cwd) return path;
  const base = cwd.endsWith('/') ? cwd : `${cwd}/`;
  return path.startsWith(base) ? path.slice(base.length) : path;
}

/** Formats a picked HTML element into a concise single-line reference for AI agents. */
export function formatPickedElement(path: string, cwd: string, fallbackTitle: string, pick: InspectPick): string {
  const file = relativePath(path, cwd) || fallbackTitle;
  const selector = pick.selector.trim() || pick.tag.trim() || 'element';
  const collapsed = pick.text.replace(/\s+/g, ' ').trim();
  const clipped = collapsed.length > MAX_TEXT_LEN ? `${collapsed.slice(0, MAX_TEXT_LEN - 1)}…` : collapsed;
  const quoted = clipped ? ` "${clipped.replace(/"/g, '\\"')}"` : '';
  return file ? `\`${file}\` (\`${selector}\`)${quoted}` : `\`${selector}\`${quoted}`;
}

/** Validates an `overlordInspectPick` payload posted from an HTML preview iframe. */
export function parseInspectPick(raw: unknown): InspectPick | null {
  if (!raw || typeof raw !== 'object') return null;
  const rec = raw as Record<string, unknown>;
  const selector = typeof rec['selector'] === 'string' ? rec['selector'] : '';
  const tag = typeof rec['tag'] === 'string' ? rec['tag'] : '';
  const text = typeof rec['text'] === 'string' ? rec['text'] : '';
  if (!selector && !tag) return null;
  return { selector, tag, text };
}

const INSPECT_SCRIPT = [
  '<script>(()=>{if(parent===window)return;let on=false,cur=null,box=null,tip=null;',
  'const esc=s=>CSS&&CSS.escape?CSS.escape(s):s.replace(/[^a-zA-Z0-9_-]/g,"\\\\$&");',
  'const seg=el=>{const t=el.tagName.toLowerCase();if(el.id)return"#"+esc(el.id);',
  'const cls=[...el.classList].filter(Boolean).slice(0,2).map(c=>"."+esc(c)).join("");',
  'let s=t+cls;const p=el.parentElement;if(!p)return s;',
  'const sib=[...p.children].filter(c=>c.tagName===el.tagName);',
  'return sib.length>1?s+":nth-of-type("+(sib.indexOf(el)+1)+")":s;};',
  'const sel=el=>{const parts=[];let n=el;while(n&&n.nodeType===1&&n!==document.body&&n!==document.documentElement&&parts.length<5){const p=seg(n);parts.unshift(p);if(p.startsWith("#"))break;n=n.parentElement;}return parts.join(" > ")||el.tagName.toLowerCase();};',
  'const place=el=>{if(!box||!tip||!el)return;const r=el.getBoundingClientRect();',
  'box.style.cssText="position:fixed;pointer-events:none;z-index:2147483647;box-sizing:border-box;border:2px solid #5b9cf6;background:rgba(91,156,246,0.16);border-radius:3px;left:"+r.left+"px;top:"+r.top+"px;width:"+r.width+"px;height:"+r.height+"px";',
  'tip.textContent=seg(el);const top=r.top>26?r.top-24:Math.min(innerHeight-24,r.bottom+4);',
  'tip.style.cssText="position:fixed;pointer-events:none;z-index:2147483647;padding:2px 6px;border-radius:4px;background:#161b24;color:#e6edf3;border:1px solid #5b9cf6;font:600 11px/1.3 ui-monospace,monospace;white-space:nowrap;max-width:80vw;overflow:hidden;text-overflow:ellipsis;left:"+Math.max(4,Math.min(innerWidth-160,r.left))+"px;top:"+top+"px";};',
  'const stop=()=>{if(!on)return;on=false;cur=null;document.documentElement.style.cursor="";box&&box.remove();tip&&tip.remove();box=tip=null;};',
  'const start=()=>{if(on)return;on=true;document.documentElement.style.cursor="crosshair";box=document.createElement("div");tip=document.createElement("div");document.documentElement.append(box,tip);};',
  'addEventListener("pointermove",e=>{if(!on)return;const t=e.target;if(t instanceof Element&&t!==box&&t!==tip){cur=t;place(t);}},true);',
  'addEventListener("scroll",()=>{if(on&&cur)place(cur);},{capture:true,passive:true});',
  'addEventListener("click",e=>{if(!on)return;e.preventDefault();e.stopPropagation();e.stopImmediatePropagation();',
  'const t=e.target instanceof Element?e.target:cur;stop();if(!t)return;',
  'const text=(t instanceof HTMLElement?t.innerText:t.textContent)||"";',
  'parent.postMessage({overlordInspectPick:{selector:sel(t),tag:t.tagName.toLowerCase(),text:text.slice(0,200)}},"*");},true);',
  'addEventListener("keydown",e=>{if(e.metaKey&&e.shiftKey&&!e.ctrlKey&&!e.altKey&&e.key.toLowerCase()==="i"){e.preventDefault();e.stopPropagation();parent.postMessage({overlordInspectToggle:true},"*");return;}',
  'if(on&&e.key==="Escape"){e.preventDefault();e.stopPropagation();stop();parent.postMessage({overlordInspect:false},"*");}},true);',
  'addEventListener("message",e=>{const d=e.data;if(d&&typeof d==="object"&&typeof d.overlordInspect==="boolean"){if(d.overlordInspect)start();else stop();}});',
  '})();</script>',
].join('');

// What comes before the content, as `shim_position` of the daemon reads it: a "<head>" in a
// comment, a script or an attribute is not the one.
const PROLOGUE =
  /^\ufeff?(?:\s|<!--[\s\S]*?-->|<(?:!doctype|html)(?=[\s>/])(?:[^>"']|"[^"]*"|'[^']*')*>)*(?:<head(?=[\s>/])(?:[^>"']|"[^"]*"|'[^']*')*>)?/i;

/** Injects the element-picker bridge into unsaved `srcdoc` HTML previews. */
export function injectInspectShim(html: string): string {
  const pos = PROLOGUE.exec(html)![0].length;
  return html.slice(0, pos) + INSPECT_SCRIPT + html.slice(pos);
}
