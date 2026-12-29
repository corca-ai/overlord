<script lang="ts">
  import { onMount } from 'svelte';
  import { ExtensionSettings } from './extension-settings.svelte.ts';

  const all = new ExtensionSettings();
  onMount(() => { void all.load(); });
</script>

<section class="ext-section" aria-label="Extensions">
  <div class="ext-head">
    <span class="ext-title">Extensions <span class="ext-scope">· this host</span></span>
    <button type="button" class="ext-reload" onclick={() => { void all.reload(); }}>Reload</button>
  </div>
  {#if all.error}<div class="ext-err" role="alert">{all.error}</div>{/if}
  {#each all.extensions as ext (ext.id)}
    <div class="ext-card">
      <div class="ext-row">
        <div class="ext-meta">
          <span class="ext-name">{ext.id}<span class="ext-kind">{ext.kind}{ext.builtin ? ' · built-in' : ''}</span></span>
          {#if ext.description}<span class="ext-desc">{ext.description}</span>{/if}
          {#if ext.command && !ext.builtin}<span class="ext-cmd">{ext.command}</span>{/if}
          {#if ext.missing_requires.length}<span class="ext-err">Missing: {ext.missing_requires.join(', ')}</span>{/if}
          {#if ext.last_error}<span class="ext-err">{ext.last_error}</span>{/if}
        </div>
        <button
          type="button"
          class="ext-toggle"
          class:active={ext.enabled}
          disabled={!ext.enabled && ext.missing_requires.length > 0}
          aria-label={ext.id}
          aria-pressed={ext.enabled}
          onclick={() => { void all.toggle(ext); }}
        >
          {ext.enabled ? 'On' : 'Off'}
        </button>
      </div>
      {#each Object.entries(ext.config) as [key, field] (key)}
        {@const of = { ext, key, secret: field.spec.secret }}
        <label class="ext-field">
          <span>{field.spec.label ?? key}</span>
          <span class="ext-input-wrap">
            {#if field.spec.type === 'bool'}
              <input
                type="checkbox"
                checked={field.value === true}
                onchange={(e) => { const box = e.currentTarget; void all.check(of, box.checked).then((checked) => { box.checked = checked; }); }}
              />
            {:else if field.spec.type === 'number'}
              <input
                type="number"
                value={all.typed(of) ?? (typeof field.value === 'number' ? field.value : '')}
                oninput={(e) => { all.type(of, e.currentTarget.value); }}
                onchange={(e) => { void all.count(of, e.currentTarget.value, e.currentTarget.validity.badInput); }}
              />
            {:else if field.spec.secret}
              <input
                type="password"
                placeholder={field.configured ? '••••••••' : 'Not set'}
                value={all.typed(of) ?? ''}
                oninput={(e) => { all.type(of, e.currentTarget.value); }}
                onchange={(e) => { void all.write(of, e.currentTarget.value); }}
              />
              {#if field.configured}
                <button type="button" class="ext-clear" onclick={() => { void all.save(of, ''); }}>Clear</button>
              {/if}
            {:else}
              <input
                type="text"
                value={all.typed(of) ?? (typeof field.value === 'string' ? field.value : '')}
                oninput={(e) => { all.type(of, e.currentTarget.value); }}
                onchange={(e) => { void all.write(of, e.currentTarget.value); }}
              />
            {/if}
          </span>
        </label>
        {#if all.why(of)}<span class="ext-err" role="alert">{all.why(of)}</span>{/if}
      {/each}
    </div>
  {/each}
</section>

<style>
  .ext-section { display:flex; flex-direction:column; gap:8px; padding-top:8px; border-top:1px solid var(--line); }
  .ext-head { display:flex; align-items:center; justify-content:space-between; }
  .ext-title { font-weight:700; font-size:calc(12px * var(--ui-scale, 1)); color:var(--fg-muted); }
  .ext-scope { font-weight:400; font-size:calc(10px * var(--ui-scale, 1)); color:var(--dim); }
  .ext-reload, .ext-clear { min-height:26px; padding:0 9px; border-radius:var(--r-control); background:var(--surface); box-shadow:var(--raised); color:var(--fg-muted); font-size:calc(11px * var(--ui-scale, 1)); }
  .ext-card { display:flex; flex-direction:column; gap:6px; padding:8px 10px; border-radius:var(--r-panel); background:var(--row); box-shadow:var(--raised); }
  .ext-row { display:flex; align-items:center; justify-content:space-between; gap:10px; }
  .ext-meta { display:flex; flex-direction:column; gap:2px; min-width:0; overflow-wrap:anywhere; }
  .ext-name { font-weight:600; font-size:calc(12px * var(--ui-scale, 1)); color:var(--fg); display:flex; flex-wrap:wrap; align-items:center; gap:6px; }
  .ext-kind { font-weight:400; font-size:calc(10px * var(--ui-scale, 1)); color:var(--dim); }
  .ext-desc, .ext-cmd { font-size:calc(11px * var(--ui-scale, 1)); color:var(--dim); }
  .ext-cmd { color:var(--fg-muted); }
  .ext-err { font-size:calc(11px * var(--ui-scale, 1)); color:var(--err-fg); overflow-wrap:anywhere; }
  .ext-toggle { flex:none; min-height:28px; padding:0 10px; border-radius:var(--r-control); background:var(--surface); box-shadow:var(--raised); color:var(--fg-muted); font-weight:600; font-size:calc(11px * var(--ui-scale, 1)); }
  .ext-toggle.active { background:var(--accent-bg); color:var(--work); box-shadow:inset 0 0 0 1px oklch(from var(--work) l c h / 0.45); }
  .ext-field { display:flex; align-items:center; justify-content:space-between; gap:8px; font-size:calc(11px * var(--ui-scale, 1)); color:var(--fg-muted); }
  .ext-input-wrap { display:inline-flex; align-items:center; gap:6px; min-width:0; }
  .ext-field input[type='text'], .ext-field input[type='password'], .ext-field input[type='number'] { width:148px; min-height:26px; padding:2px 6px; border:1px solid var(--line); border-radius:var(--r-control); background:var(--ground); color:var(--fg); font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); }
</style>
