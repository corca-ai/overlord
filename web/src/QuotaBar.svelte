<script lang="ts">
 import AgentIcon from './AgentIcon.svelte';
 import QuotaDetail from './QuotaDetail.svelte';
 import {accountHosts,quotaRows,quotaWindow,resetIn,bankedText,quotaColors} from './quotas';
 import type {Quotas,QuotaAccount} from './quotas';
 // `columns`: a grid template that aligns the label column to the message column edge
 // and splits the message column into 4 equal tracks (5h, 7d, month, banked).
 let {snapshots,byHost,now,columns=''}:{snapshots:readonly Quotas[];byHost?:Readonly<Record<string,Quotas>>;now:number;columns?:string}=$props();
 const rows=$derived(quotaRows(snapshots,now));
 const NONE='–';
 const periods=['5h','7d','month'] as const;
 const DISPLAY_LABELS:Readonly<Record<string,string>>={codex:'codex',claude:'claude',google:'antigravity',go:'opencode'};
 function displayName(key:string):string {const p=key.split(':')[0]??'';return DISPLAY_LABELS[p]??p;}
 function detailTitle(key:string,label:string):string {const p=key.split(':')[0]??'';return p==='google'?'Antigravity':p==='go'?'OpenCode':label;}
 const color=$derived(quotaColors(rows.flatMap(row=>periods.flatMap(period=>{const window=quotaWindow(row.account,period,now);return window?[window]:[];})),now));
 // A column nobody has data for goes blank but keeps its track, so the others never shift.
 const used=$derived({...Object.fromEntries(periods.map(period=>[period,rows.some(row=>quotaWindow(row.account,period,now)!==null)])),banked:rows.some(row=>bankedText(row.account,now)!==NONE)} as Record<(typeof periods)[number]|'banked',boolean>);
 let expandedKey=$state('');
 function toggle(key:string):void {expandedKey=expandedKey===key?'':key;}
 function splitMetric(text:string):[string,string,string] {const m=/^(\d+)(\.\d+)?([mhd])$/.exec(text);return m?[m[1]!,m[2]??'',m[3]!]:[text,'',''];}
 // The daemon collects every 10 minutes and the page asks every 10: healthy data is up to 20 minutes old.
 function stale(a:QuotaAccount|null):boolean {return a!==null&&(!!a.error||now-a.updatedAt>25*60*1000);}
 function details(a:QuotaAccount|null):string {
  if(!a)return 'Account data has not arrived yet';
  return [a.windows.map(w=>`${w.label}: ${w.remaining}% remaining; reset ${w.resetsAt===null?'unknown':new Date(w.resetsAt*1000).toLocaleString()}`).join('\n'),a.banked===null?'':`Banked resets: ${bankedText(a,now)}\n${a.bankedExpiries.map((t,i)=>`${i+1}: ${t===null?'expiry unknown':new Date(t*1000).toLocaleString()}`).join('\n')}`,`Updated ${new Date(a.updatedAt).toLocaleString()}`,a.error].filter(Boolean).join('\n');
 }
</script>
{#snippet metric(text:string)}{@const [whole,frac,unit]=splitMetric(text)}{whole}{#if frac}<span class="frac">{frac}</span>{/if}{#if unit}<span class="unit">{unit}</span>{/if}{/snippet}
<div class="quotas" style:--quota-columns={columns||null} aria-label="Subscription quotas: remaining percent and time until reset; individual banked reset expiry times">
 <div class="quota headings" aria-hidden="true"><span></span>{#each periods as period}<span>{used[period]?period:''}</span>{/each}<span class="banked">{used.banked?'banked':''}</span></div>
 {#each rows as row (row.key)}
  <button type="button" class="quota quota-row" class:stale={stale(row.account)} class:selected={expandedKey===row.key} aria-expanded={expandedKey===row.key} title={details(row.account)} onclick={()=>{toggle(row.key);}}>
   <span class="label" title={row.label}><AgentIcon agent={row.key.startsWith('google:')?'agy':row.key.split(':')[0]??''} account={row.key.startsWith('codex:')?Number(row.key.split(':')[1])+1:undefined} /><span class="name">{displayName(row.key)}</span></span>
   {#if row.account?.windows.some(w=>w.resetsAt===null||w.resetsAt*1000>now)}
    {#each periods as period}
     {@const window=quotaWindow(row.account,period,now)}
     <span class="window">{#if window}<span class="pie" style:--remaining={`${window.remaining}%`} style:color={color(window)} role="img" aria-label={`${Math.floor(window.remaining)}% remaining`}></span><span class="reset">{@render metric(resetIn(window.resetsAt,now))}</span>{:else if used[period]}<span class="none">{NONE}</span>{/if}</span>
    {/each}
   {:else}
    <span class="unavailable">{row.account?.error==='login required'?'login required':row.account?'unavailable':'not connected'}</span>
   {/if}
   <span class="banked">{#if used.banked}{#each bankedText(row.account,now).split(', ') as part, i}{#if i > 0}, {/if}{#if part===NONE}<span class="none">{NONE}</span>{:else}{@render metric(part)}{/if}{/each}{/if}</span>
  </button>
  {#if expandedKey===row.key}
   <QuotaDetail {row} title={detailTitle(row.key,row.label)} hosts={accountHosts(byHost,row.account)} {now} {color} isStale={stale(row.account)} onclose={()=>{expandedKey='';}} />
  {/if}
 {/each}
</div>
<style>
 .quotas { flex:none; padding:6px calc(var(--sr) + 7px) 8px calc(var(--sl) + 8px); color:var(--dim); font-family:-apple-system,BlinkMacSystemFont,system-ui,'Segoe UI',sans-serif; font-variant-numeric:tabular-nums; font-size:calc(11px * var(--ui-scale, 1)); line-height:calc(20px * var(--ui-scale, 1)); }
 /* Label spans host+dirname; 5h, 7d, month, banked divide the message column into 4 equal tracks. */
 .quota { display:grid; grid-template-columns:var(--quota-columns,110px repeat(4,minmax(0,1fr))); min-width:0; white-space:nowrap; }
 .quota-row { width:100%; padding:1px 0; border-radius:var(--r-control); background:transparent; color:inherit; font:inherit; text-align:left; cursor:pointer; }
 .quota-row:hover { background:var(--veil-soft); }
 .quota-row.selected { background:oklch(from var(--ind-check) l c h / 0.12); }
 /* As small as the unit in a figure below. */
 .headings { font-size:calc(9px * var(--ui-scale, 1)); }
 .label { display:flex; align-items:center; gap:6px; min-width:0; padding-right:9px; color:var(--fg); }
 .name { min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:calc(11px * var(--ui-scale, 1)); color:var(--fg-muted); }
 .window { display:flex; gap:3px; min-width:0; padding-right:4px; align-items:baseline; overflow:hidden; font-size:calc(11px * var(--ui-scale, 1)); }
 .pie { display:inline-block; flex:0 0 calc(11px * var(--ui-scale, 1)); width:calc(11px * var(--ui-scale, 1)); height:calc(11px * var(--ui-scale, 1)); border-radius:50%; align-self:center; background:conic-gradient(currentColor var(--remaining),oklch(from var(--faint) l c h / 0.19) 0); box-shadow:inset 0 0 0 .5px currentColor; transition:color var(--state) ease; }
 .reset { margin-left:1px; min-width:0; overflow:hidden; text-overflow:ellipsis; }
 .frac { font-size:0.72em; letter-spacing:-0.04em; opacity:0.9; }
 .unit { margin-left:1px; font-size:0.82em; opacity:0.82; }
 .quota > .unavailable { grid-column:2 / 5; min-width:0; overflow:hidden; text-overflow:ellipsis; }
 .quota > .banked { grid-column:5; min-width:0; overflow:hidden; text-overflow:ellipsis; }
 .none { color:oklch(from var(--faint) l c h / 0.5); }
 .stale .window,.stale .banked { opacity:.65; }
</style>
