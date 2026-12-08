// Overlord Pi request bridge. No timers, subprocesses, networking, or prompt changes.
import { mkdirSync, writeFileSync, renameSync, unlinkSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { homedir } from 'node:os';
import type { ExtensionAPI, ExtensionContext } from '@earendil-works/pi-coding-agent';

function prefix(text: string): string | null {
  const chars = Array.from(text.replace(/\s+/gu, ' ').trim());
  return chars.length ? chars.slice(0,240).join('') + (chars.length > 240 ? '…' : '') : null;
}
function fromBranch(ctx: ExtensionContext): string | null {
  for (const entry of [...ctx.sessionManager.getBranch()].reverse()) {
    if (entry.type !== 'message' || entry.message.role !== 'user') continue;
    const content = entry.message.content;
    return typeof content === 'string' ? prefix(content) : prefix(content.map(b => b.type === 'text' ? b.text : '').join(' ')) ?? (content.some(b => b.type === 'image') ? '[image]' : null);
  }
  return null;
}
export default function (pi: ExtensionAPI): void {
  const root = process.env['OVERLORD_SOCK'] ? dirname(process.env['OVERLORD_SOCK']) : join(homedir(),'.overlord');
  const dir = join(root,'pi'), path = join(dir,`${process.pid}.json`), temporary = path + '.tmp';
  const startedAt = Math.round(Date.now()-process.uptime()*1000);
  let latest: string | null = null;
  const save = (ctx: ExtensionContext): void => {
    try {
      mkdirSync(dir,{recursive:true,mode:0o700});
      writeFileSync(temporary,JSON.stringify({pid:process.pid,started_at:startedAt,cwd:ctx.cwd,
        session_id:ctx.sessionManager.getSessionId(),latest_request:latest}),{mode:0o600});
      renameSync(temporary,path);
    } catch { /* Monitoring must never interrupt a Pi session. */ }
  };
  pi.on('session_start',(_event,ctx) => { latest = fromBranch(ctx); save(ctx); });
  pi.on('input',(event,ctx) => {
    if (event.source !== 'extension') { latest = prefix(event.text) ?? (event.images?.length ? '[image]' : null); save(ctx); }
  });
  pi.on('session_shutdown',() => { try { unlinkSync(path); } catch {} });
}
