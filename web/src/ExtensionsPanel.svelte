<script lang="ts">
  import {
    fetchCapabilities,
    reloadExtensions,
    updateExtensionConfig,
    type PublicExtension,
  } from './extensions';
  import { errorMessage } from './protocol';

  let extensions = $state<PublicExtension[]>([]);
  let busy = $state(false);
  let errText = $state('');

  $effect(() => {
    void load();
  });

  async function load(): Promise<void> {
    try {
      const caps = await fetchCapabilities();
      extensions = caps.extensions;
      errText = '';
    } catch (e: unknown) {
      errText = errorMessage(e);
    }
  }

  async function reload(): Promise<void> {
    if (busy) return;
    busy = true;
    errText = '';
    try {
      extensions = (await reloadExtensions()).extensions;
    } catch (e: unknown) {
      errText = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  async function toggle(ext: PublicExtension): Promise<void> {
    if (busy) return;
    busy = true;
    errText = '';
    try {
      extensions = (await updateExtensionConfig({ id: ext.id, enabled: !ext.enabled })).extensions;
    } catch (e: unknown) {
      errText = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  async function saveField(ext: PublicExtension, key: string, value: string | boolean | number, secret: boolean): Promise<void> {
    if (busy) return;
    busy = true;
    errText = '';
    try {
      const patch = secret
        ? { id: ext.id, secrets: { [key]: String(value) } }
        : { id: ext.id, config: { [key]: value } };
      extensions = (await updateExtensionConfig(patch)).extensions;
    } catch (e: unknown) {
      errText = errorMessage(e);
    } finally {
      busy = false;
    }
  }
</script>

<section class="ext-section" aria-label="Extensions">
  <div class="ext-head">
    <span class="ext-title">Extensions</span>
    <button type="button" class="ext-reload" disabled={busy} onclick={reload}>Reload</button>
  </div>
  {#if errText}<div class="ext-err">{errText}</div>{/if}
  {#each extensions as ext (ext.id)}
    <div class="ext-card">
      <div class="ext-row">
        <div class="ext-meta">
          <span class="ext-name">{ext.id}<span class="ext-kind">{ext.kind}{ext.builtin ? ' · built-in' : ''}</span></span>
          {#if ext.description}<span class="ext-desc">{ext.description}</span>{/if}
          {#if ext.missing_requires.length}<span class="ext-err">Missing: {ext.missing_requires.join(', ')}</span>{/if}
          {#if ext.last_error}<span class="ext-err">{ext.last_error}</span>{/if}
        </div>
        <button
          type="button"
          class="ext-toggle"
          class:active={ext.enabled}
          disabled={busy || (!ext.enabled && ext.missing_requires.length > 0)}
          aria-pressed={ext.enabled}
          onclick={() => { void toggle(ext); }}
        >
          {ext.enabled ? 'On' : 'Off'}
        </button>
      </div>
      {#each Object.entries(ext.config) as [key, field] (key)}
        <label class="ext-field">
          <span>{field.spec.label ?? key}</span>
          {#if field.spec.type === 'bool'}
            <input
              type="checkbox"
              checked={field.value === true}
              onchange={(e) => { void saveField(ext, key, e.currentTarget.checked, false); }}
            />
          {:else if field.spec.type === 'number'}
            <input
              type="number"
              value={typeof field.value === 'number' ? field.value : ''}
              onchange={(e) => { const n = Number(e.currentTarget.value); if (Number.isFinite(n)) void saveField(ext, key, n, false); }}
            />
          {:else}
            <input
              type={field.spec.secret ? 'password' : 'text'}
              value={field.spec.secret ? '' : (typeof field.value === 'string' ? field.value : '')}
              placeholder={field.spec.secret ? (field.configured ? '••••••••' : 'Not set') : ''}
              onchange={(e) => { void saveField(ext, key, e.currentTarget.value, field.spec.secret); }}
            />
          {/if}
        </label>
      {/each}
    </div>
  {/each}
</section>

<style>
  .ext-section { display:flex; flex-direction:column; gap:8px; padding-top:8px; border-top:1px solid var(--line); }
  .ext-head { display:flex; align-items:center; justify-content:space-between; }
  .ext-title { font-weight:700; font-size:calc(12px * var(--ui-scale, 1)); color:var(--fg-muted); }
  .ext-reload { min-height:26px; padding:0 9px; border-radius:6px; background:var(--surface); color:var(--fg-muted); font-size:calc(11px * var(--ui-scale, 1)); }
  .ext-card { display:flex; flex-direction:column; gap:6px; padding:8px 10px; border-radius:8px; background:var(--row); }
  .ext-row { display:flex; align-items:center; justify-content:space-between; gap:10px; }
  .ext-meta { display:flex; flex-direction:column; gap:2px; min-width:0; }
  .ext-name { font-weight:600; font-size:calc(12px * var(--ui-scale, 1)); color:var(--fg); display:flex; align-items:center; gap:6px; }
  .ext-kind { font-weight:400; font-size:calc(10px * var(--ui-scale, 1)); color:var(--dim); }
  .ext-desc { font-size:calc(11px * var(--ui-scale, 1)); color:var(--dim); }
  .ext-err { font-size:calc(11px * var(--ui-scale, 1)); color:var(--err-fg); }
  .ext-toggle { flex:none; min-height:28px; padding:0 10px; border-radius:6px; background:var(--surface); color:var(--fg-muted); font-weight:600; font-size:calc(11px * var(--ui-scale, 1)); }
  .ext-toggle.active { background:oklch(0.32 0.06 250); color:var(--work); box-shadow:inset 0 0 0 1px oklch(0.70 0.16 250 / 0.45); }
  .ext-field { display:flex; align-items:center; justify-content:space-between; gap:8px; font-size:calc(11px * var(--ui-scale, 1)); color:var(--fg-muted); }
  .ext-field input[type='text'], .ext-field input[type='password'], .ext-field input[type='number'] { flex:1; max-width:180px; min-height:26px; padding:2px 6px; border:1px solid var(--line); border-radius:5px; background:var(--termbg); color:var(--fg); font-family:var(--mono); font-size:calc(11px * var(--ui-scale, 1)); }
</style>
