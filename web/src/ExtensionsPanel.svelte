<script lang="ts">
  import { fetchCapabilities, reloadExtensions, updateExtensionConfig, type PublicExtension } from './extensions';
  import { errorMessage } from './protocol';

  let extensions = $state<PublicExtension[]>([]);
  let busy = $state(false);
  let errText = $state('');
  let reqSeq = 0;

  $effect(() => {
    void load();
  });

  async function load(): Promise<void> {
    const seq = ++reqSeq;
    try {
      const caps = await fetchCapabilities();
      if (seq !== reqSeq) return;
      extensions = caps.extensions;
      errText = '';
    } catch (e: unknown) {
      if (seq === reqSeq) errText = errorMessage(e);
    }
  }

  async function runMutation(fn: () => Promise<{ extensions: PublicExtension[] }>): Promise<boolean> {
    if (busy) return false;
    const seq = ++reqSeq;
    busy = true;
    errText = '';
    try {
      const res = await fn();
      if (seq === reqSeq) extensions = res.extensions;
      return true;
    } catch (e: unknown) {
      if (seq === reqSeq) errText = errorMessage(e);
      return false;
    } finally {
      busy = false;
    }
  }

  function reload(): void {
    void runMutation(() => reloadExtensions());
  }

  function toggle(ext: PublicExtension): void {
    void runMutation(() => updateExtensionConfig({ id: ext.id, enabled: !ext.enabled }));
  }

  async function saveField(
    ext: PublicExtension,
    key: string,
    value: string | boolean | number,
    secret: boolean,
  ): Promise<boolean> {
    const patch = secret
      ? { id: ext.id, secrets: { [key]: String(value) } }
      : { id: ext.id, config: { [key]: value } };
    return runMutation(() => updateExtensionConfig(patch));
  }

  async function onSecretChange(ext: PublicExtension, key: string, input: HTMLInputElement): Promise<void> {
    const raw = input.value;
    if (!raw) return;
    if (await saveField(ext, key, raw, true)) input.value = '';
  }

  async function onNumberChange(ext: PublicExtension, key: string, input: HTMLInputElement, secret: boolean): Promise<void> {
    const raw = input.value.trim();
    if (!raw) return;
    const n = Number(raw);
    if (Number.isFinite(n)) await saveField(ext, key, n, secret);
  }
</script>

<section class="ext-section" aria-label="Extensions">
  <div class="ext-head">
    <span class="ext-title">Extensions <span class="ext-scope">· this host</span></span>
    <button type="button" class="ext-reload" disabled={busy} onclick={reload}>Reload</button>
  </div>
  {#if errText}<div class="ext-err" role="alert">{errText}</div>{/if}
  {#each extensions as ext (ext.id)}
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
          disabled={busy || (!ext.enabled && ext.missing_requires.length > 0)}
          aria-pressed={ext.enabled}
          onclick={() => { toggle(ext); }}
        >
          {ext.enabled ? 'On' : 'Off'}
        </button>
      </div>
      {#each Object.entries(ext.config) as [key, field] (key)}
        <label class="ext-field">
          <span>{field.spec.label ?? key}</span>
          <span class="ext-input-wrap">
            {#if field.spec.type === 'bool'}
              <input
                type="checkbox"
                disabled={busy}
                checked={field.value === true}
                onchange={(e) => { void saveField(ext, key, e.currentTarget.checked, field.spec.secret); }}
              />
            {:else if field.spec.type === 'number'}
              <input
                type="number"
                disabled={busy}
                value={typeof field.value === 'number' ? field.value : ''}
                onchange={(e) => { void onNumberChange(ext, key, e.currentTarget, field.spec.secret); }}
              />
            {:else if field.spec.secret}
              <input
                type="password"
                disabled={busy}
                placeholder={field.configured ? '••••••••' : 'Not set'}
                onchange={(e) => { void onSecretChange(ext, key, e.currentTarget); }}
              />
              {#if field.configured}
                <button type="button" class="ext-clear" disabled={busy} onclick={() => { void saveField(ext, key, '', true); }}>Clear</button>
              {/if}
            {:else}
              <input
                type="text"
                disabled={busy}
                value={typeof field.value === 'string' ? field.value : ''}
                onchange={(e) => { void saveField(ext, key, e.currentTarget.value, false); }}
              />
            {/if}
          </span>
        </label>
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
