<script lang="ts">
  import CloseIcon from './CloseIcon.svelte';
  import { onMount } from 'svelte';
  import { cubicOut } from 'svelte/easing';
  import { slide } from 'svelte/transition';
  import { hasOpenModal, onEscapeCapture, prefersReducedMotion } from './dom-guards';
  import { MOVE_MS } from './swipe-motion';
  import {
    expiresIn,
    formatRelativeAge,
    formatResetFull,
    paceLabel,
    type QuotaRow,
    type QuotaWindow,
  } from './quotas';

  interface Props {
    row: QuotaRow;
    title: string;
    hosts: readonly string[];
    now: number;
    color: (w: QuotaWindow) => string;
    isStale: boolean;
    onclose: () => void;
  }

  let { row, title, hosts, now, color, isStale, onclose }: Props = $props();
  const account = $derived(row.account);
  let panel: HTMLElement;

  function formatLocalTime(ms: number): string {
    return new Date(ms).toLocaleString(undefined, {
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
    });
  }

  function isExpired(w: QuotaWindow): boolean {
    return w.resetsAt !== null && w.resetsAt * 1000 <= now;
  }

  onMount(() =>
    onEscapeCapture((e) => {
      // On its way out, it is inert and has nothing left to close.
      if (panel.inert) return;
      // Typed into the terminal, where it interrupts the agent.
      if (hasOpenModal() || document.activeElement?.id === 'terminal-input') return;
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }),
  );
</script>

<div
  class="quota-detail"
  role="region"
  aria-label="{title} quota details"
  bind:this={panel}
  transition:slide={{ duration: prefersReducedMotion() ? 0 : MOVE_MS, easing: cubicOut }}
>
  <div class="qd-head">
    <span class="qd-title">{title}</span>
    {#if hosts.length > 0}
      <span class="qd-hosts">
        {#each hosts as h (h)}<span class="qd-host">{h}</span>{/each}
      </span>
    {/if}
    <button type="button" class="qd-close" aria-label="Close quota details" onclick={onclose}><CloseIcon size={12} /></button>
  </div>

  {#if !account}
    <p class="qd-empty">Account data has not arrived yet.</p>
  {:else}
    {#if account.error}
      <p class="qd-error">{account.error}</p>
    {:else if isStale}
      <p class="qd-warn">Data is stale ({formatRelativeAge(account.updatedAt, now)})</p>
    {/if}

    {#if account.windows.length > 0}
      <div class="qd-windows">
        {#each account.windows as w, idx (`${w.label}:${idx}`)}
          {@const expired = isExpired(w)}
          {@const pace = expired ? 'expired' : paceLabel(w, now)}
          {@const tint = expired ? 'var(--dim)' : color(w)}
          <div class="qd-win" class:expired>
            <div class="qd-win-top">
              <span class="qd-win-label">{w.label}</span>
              <span class="qd-win-pct" style:color={tint}>{Math.floor(w.remaining)}%</span>
              {#if pace}<span class="qd-pace" style:color={tint}>{pace}</span>{/if}
              <span class="qd-win-reset">{formatResetFull(w.resetsAt, now)}</span>
            </div>
            <div class="qd-bar" aria-hidden="true">
              <div class="qd-bar-fill" style:width="{Math.max(0, Math.min(100, w.remaining))}%" style:background={tint}></div>
            </div>
            {#if w.resetsAt !== null}
              <div class="qd-win-at">Resets {formatLocalTime(w.resetsAt * 1000)}</div>
            {/if}
          </div>
        {/each}
      </div>
    {:else}
      <p class="qd-empty">No active quota windows.</p>
    {/if}

    {#if account.banked !== null}
      <div class="qd-banked">
        <div class="qd-section-label">Banked resets ({account.banked})</div>
        {#if account.banked > 0}
          <div class="qd-banked-list">
            {#each account.bankedExpiries.slice(0, account.banked) as exp, i (i)}
              <div class="qd-banked-row">
                <span>#{i + 1}</span>
                <span>{exp === null ? 'expiry unknown' : `${expiresIn(exp, now)} · ${formatLocalTime(exp * 1000)}`}</span>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    <div class="qd-foot">
      <span>Updated {formatRelativeAge(account.updatedAt, now)}</span>
      {#if account.updatedAt > 0}
        <span>{formatLocalTime(account.updatedAt)}</span>
      {/if}
    </div>
  {/if}
</div>

<style>
  .quota-detail {
    margin: 4px 0 6px;
    padding: 8px 10px;
    border-radius: var(--r-panel);
    border: 1px solid var(--veil);
    background: oklch(from var(--bg) l c h / 0.92);
    color: var(--fg);
    display: flex;
    flex-direction: column;
    gap: 8px;
    white-space: normal;
  }
  .qd-head {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .qd-title {
    font-weight: 600;
    font-size: calc(12px * var(--ui-scale, 1));
    color: var(--fg);
  }
  .qd-hosts {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .qd-host {
    padding: 1px 5px;
    border-radius: var(--r-mark);
    background: var(--veil-soft);
    color: var(--dim);
    font-size: calc(10px * var(--ui-scale, 1));
    line-height: 1.4;
  }
  .qd-close {
    margin-left: auto;
    width: 22px;
    height: 22px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--r-control);
    background: transparent;
    color: var(--dim);
    font-size: 11px;
  }
  .qd-close:hover {
    background: var(--veil-soft);
    color: var(--fg);
  }
  .qd-empty {
    margin: 0;
    color: var(--dim);
    font-size: calc(11px * var(--ui-scale, 1));
  }
  .qd-error {
    margin: 0;
    padding: 4px 6px;
    border-radius: var(--r-control);
    background: oklch(from var(--err-quiet) l c h / 0.45);
    color: var(--err-fg);
    font-size: calc(11px * var(--ui-scale, 1));
  }
  .qd-warn {
    margin: 0;
    color: var(--need);
    font-size: calc(11px * var(--ui-scale, 1));
  }
  .qd-windows {
    display: flex;
    flex-direction: column;
    gap: 7px;
  }
  .qd-win {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .qd-win.expired {
    opacity: 0.55;
  }
  .qd-win-top {
    display: flex;
    align-items: baseline;
    gap: 6px;
    font-size: calc(11.5px * var(--ui-scale, 1));
  }
  .qd-win-label {
    min-width: 38px;
    color: var(--fg-muted);
    font-weight: 600;
  }
  .qd-win-pct {
    font-weight: 600;
  }
  .qd-pace {
    font-size: calc(10px * var(--ui-scale, 1));
    opacity: 0.9;
  }
  .qd-win-reset {
    margin-left: auto;
    color: var(--dim);
    font-size: calc(11px * var(--ui-scale, 1));
  }
  .qd-bar {
    height: 4px;
    border-radius: var(--r-pill);
    background: var(--veil-soft);
    overflow: hidden;
  }
  .qd-bar-fill {
    height: 100%;
    border-radius: var(--r-pill);
    transition: width var(--move) var(--glide);
  }
  .qd-win-at {
    color: var(--dim);
    font-size: calc(10px * var(--ui-scale, 1));
    line-height: 1.2;
  }
  .qd-banked {
    padding-top: 6px;
    border-top: 1px solid var(--veil-soft);
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .qd-section-label {
    color: var(--fg-muted);
    font-size: calc(10.5px * var(--ui-scale, 1));
    font-weight: 600;
  }
  .qd-banked-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .qd-banked-row {
    display: flex;
    justify-content: space-between;
    color: var(--dim);
    font-size: calc(10.5px * var(--ui-scale, 1));
  }
  .qd-foot {
    padding-top: 5px;
    border-top: 1px solid var(--veil-soft);
    display: flex;
    justify-content: space-between;
    gap: 8px;
    color: var(--dim);
    font-size: calc(10px * var(--ui-scale, 1));
  }
</style>
