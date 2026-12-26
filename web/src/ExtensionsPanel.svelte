<script lang="ts">
  import { fetchCapabilities, reloadExtensions, updateExtensionConfig, type PublicExtension } from './extensions';
  import { errorMessage } from './protocol';

  let extensions = $state<PublicExtension[]>([]);
  /** Changes go one after another. Disabled meanwhile, a control would swallow the very click that left a field. */
  let last: Promise<unknown> = Promise.resolve();
  let errText = $state('');
  /** Why a field was not saved, by its name. */
  let refused = $state<Record<string, string>>({});
  /** What is typed and not saved yet, which no answer of the host replaces. */
  let typing = $state<Record<string, string>>({});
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

  function runMutation(fn: () => Promise<{ extensions: PublicExtension[] }>): Promise<string> {
    const run = last.then(() => mutate(fn));
    last = run;
    return run;
  }

  /** Why it failed; '' when it did not. */
  async function mutate(fn: () => Promise<{ extensions: PublicExtension[] }>): Promise<string> {
    const seq = ++reqSeq;
    try {
      const res = await fn();
      if (seq === reqSeq) extensions = res.extensions;
      return '';
    } catch (e: unknown) {
      return errorMessage(e);
    }
  }

  async function reload(): Promise<void> {
    errText = await runMutation(() => reloadExtensions());
  }

  async function toggle(ext: PublicExtension): Promise<void> {
    // As it is once the changes before this one are through.
    const enabled = (): boolean => (extensions.find((e) => e.id === ext.id) ?? ext).enabled;
    errText = await runMutation(() => updateExtensionConfig({ id: ext.id, enabled: !enabled() }));
  }

  async function saveField(
    ext: PublicExtension,
    key: string,
    value: string | boolean | number | null,
    secret: boolean,
  ): Promise<boolean> {
    const patch = secret
      ? { id: ext.id, secrets: { [key]: String(value) } }
      : { id: ext.id, config: { [key]: value } };
    const why = await runMutation(() => updateExtensionConfig(patch));
    refused[typingKey(ext, key)] = why;
    return !why;
  }

  async function onBoolChange(ext: PublicExtension, key: string, input: HTMLInputElement, secret: boolean): Promise<void> {
    if (await saveField(ext, key, input.checked, secret)) return;
    input.checked = extensions.find((e) => e.id === ext.id)?.config[key]?.value === true;
  }

  const typingKey = (ext: PublicExtension, key: string): string => `${ext.id} ${key}`;

  async function onTextChange(ext: PublicExtension, key: string, text: string, secret: boolean): Promise<void> {
    const id = typingKey(ext, key);
    typing[id] = text;
    if (secret && !text) return;
    if ((await saveField(ext, key, text, secret)) && typing[id] === text) delete typing[id];
  }

  async function onNumberChange(ext: PublicExtension, key: string, input: HTMLInputElement, secret: boolean): Promise<void> {
    const id = typingKey(ext, key), text = input.value;
    // What is no number reads as empty from the browser's own field, and as it is from Overlord's keyboard.
    if (input.validity.badInput || !Number.isFinite(Number(text))) { refused[id] = 'Not a number'; return; }
    typing[id] = text;
    if (secret && !text.trim()) return;
    // Without a value the extension goes by its own default.
    if ((await saveField(ext, key, text.trim() ? Number(text) : null, secret)) && typing[id] === text) delete typing[id];
  }
</script>

<section class="ext-section" aria-label="Extensions">
  <div class="ext-head">
    <span class="ext-title">Extensions <span class="ext-scope">· this host</span></span>
    <button type="button" class="ext-reload" onclick={() => { void reload(); }}>Reload</button>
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
          disabled={!ext.enabled && ext.missing_requires.length > 0}
          aria-label={ext.id}
          aria-pressed={ext.enabled}
          onclick={() => { void toggle(ext); }}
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
                checked={field.value === true}
                onchange={(e) => { void onBoolChange(ext, key, e.currentTarget, field.spec.secret); }}
              />
            {:else if field.spec.type === 'number'}
              <input
                type="number"
                value={typing[typingKey(ext, key)] ?? (typeof field.value === 'number' ? field.value : '')}
                oninput={(e) => { typing[typingKey(ext, key)] = e.currentTarget.value; }}
                onchange={(e) => { void onNumberChange(ext, key, e.currentTarget, field.spec.secret); }}
              />
            {:else if field.spec.secret}
              <input
                type="password"
                placeholder={field.configured ? '••••••••' : 'Not set'}
                value={typing[typingKey(ext, key)] ?? ''}
                oninput={(e) => { typing[typingKey(ext, key)] = e.currentTarget.value; }}
                onchange={(e) => { void onTextChange(ext, key, e.currentTarget.value, true); }}
              />
              {#if field.configured}
                <button type="button" class="ext-clear" onclick={() => { void saveField(ext, key, '', true); }}>Clear</button>
              {/if}
            {:else}
              <input
                type="text"
                value={typing[typingKey(ext, key)] ?? (typeof field.value === 'string' ? field.value : '')}
                oninput={(e) => { typing[typingKey(ext, key)] = e.currentTarget.value; }}
                onchange={(e) => { void onTextChange(ext, key, e.currentTarget.value, false); }}
              />
            {/if}
          </span>
        </label>
        {#if refused[typingKey(ext, key)]}<span class="ext-err" role="alert">{refused[typingKey(ext, key)]}</span>{/if}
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
