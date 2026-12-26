<script lang="ts">
  import { onDestroy, onMount, untrack } from 'svelte';
  import './vkb.css';
  import { HeldKeys } from './held-keys';
  import { createHangulComposer } from './hangul';
  import { controlText } from './terminal-input';
  import type { Direction } from './direction-pad';
  import { middleDragAxis, swipeDownFirst, swipeUpCancelled, swipeUpShift } from './vkb-gesture';
  import type { KeySpec } from './vkb-symbols';
  import type { ArcMenuId } from './vkb-arc-menu';
  import VkbBackspace from './VkbBackspace.svelte';
  import VkbBottomRow from './VkbBottomRow.svelte';
  import {
    displayOf,
    EN_ROWS,
    evalVerticalStack,
    flipVerticalAxis,
    isPendingChar,
    KO_ROWS,
    POPUP_DELAY_MS,
    shouldUseCharNub,
    showCharPopup,
    type ActiveChar,
    type CharHandlers,
    type CharVisualState,
    type ScrollTarget,
  } from './VkbKey.svelte';
  import VkbLetters from './VkbLetters.svelte';
  import VkbModButton, { type ModAlt } from './VkbModButton.svelte';
  import VkbNumRow from './VkbNumRow.svelte';
  import VkbSymbolPanel from './VkbSymbolPanel.svelte';

  interface Props {
    disabled: boolean;
    control: boolean;
    oncontrol: () => void;
    oncopy: () => void;
    onpaste: () => void;
    onhide: () => void;
    ontext: (text: string, ime?: boolean) => void;
    onkey: (key: string) => unknown;
    oncompose: (text: string) => void;
    onmenu?: ((id: ArcMenuId) => void) | undefined;
  }

  let { disabled, control, oncontrol, oncopy, onpaste, onhide, ontext, onkey, oncompose, onmenu }: Props = $props();

  type Lang = 'ko' | 'en';
  type PanelMode = 'text' | 'emoji' | 'math';
  type Shift = 'off' | 'once' | 'caps';

  const STORAGE_KEY = 'overlord:vkb:lang';
  function savedLang(): Lang {
    try { return localStorage.getItem(STORAGE_KEY) === 'ko' ? 'ko' : 'en'; }
    catch { return 'en'; }
  }

  let lang = $state<Lang>(savedLang());
  let mode = $state<PanelMode>('text');
  let shift = $state<Shift>('off');
  let shiftHeld = $state(false);
  let shiftChordUsed = $state(false);
  let ctrlHeld = $state(false);
  let ctrlChordUsed = $state(false);
  let alt = $state(false);
  let altHeld = $state(false);
  let altChordUsed = $state(false);

  const shiftActive = $derived(shift !== 'off' || shiftHeld);
  const ctrlActive = $derived(control || ctrlHeld);
  const altActive = $derived(alt || altHeld);

  let charState = $state<CharVisualState>({ id: '', popId: '', shiftedId: '', downId: '', altIndex: 0 });
  let ready = $state(false);
  let resetEpoch = $state(0);
  let openPopCount = $state(0);
  let nubHudOpen = $state(false);
  let arcOpen = $state(false);
  let emojiPage = $state(0);
  let mathPage = $state(0);
  let lastShiftTap = 0;

  let numRowRef = $state<VkbNumRow>();
  let symbolRef = $state<VkbSymbolPanel>();
  let lettersRef = $state<VkbLetters>();
  let bottomRef = $state<VkbBottomRow>();

  const JAMO = /^[ㄱ-ㅎㅏ-ㅣ]$/;
  const composer = createHangulComposer();
  const activeChars = new Map<number, ActiveChar>();
  const held = new HeldKeys();

  const SHIFT_ALTS: readonly ModAlt[] = [
    { label: 'esc', run: pressEsc },
    { label: '⇥', run: () => { flush(); onkey('Tab'); } },
    { label: '⇤', run: () => { flush(); onkey('BTab'); } },
  ];

  const LANG_ALTS: readonly ModAlt[] = [
    { label: '☺', smile: true, run: () => { openMode('emoji'); } },
    { label: 'Σ', run: () => { openMode('math'); } },
  ];

  const rows = $derived(lang === 'ko' ? KO_ROWS : EN_ROWS);
  const langKeyLabel = $derived(mode === 'text' ? (lang === 'ko' ? 'EN' : '한') : (lang === 'ko' ? '한' : 'EN'));
  const popupOpen = $derived(Boolean(charState.popId) || openPopCount > 0);

  const handlePopChange = (open: boolean): void => { openPopCount = Math.max(0, openPopCount + (open ? 1 : -1)); };
  const handleShiftHold = (down: boolean): void => { if (down) settle(true); shiftHeld = down; shiftChordUsed = false; };
  const handleCtrlHold = (down: boolean): void => { if (down) settle(true); ctrlHeld = down; ctrlChordUsed = false; };
  const handleAltHold = (down: boolean): void => { if (down) settle(true); altHeld = down; altChordUsed = false; };

  onMount(() => { requestAnimationFrame(() => { ready = true; }); });

  export function flush(): void {
    const text = composer.flush();
    oncompose('');
    if (text) ontext(text, true);
  }

  /** For another terminal: what was armed was meant for the last one. */
  export function disarm(): void { alt = false; }

  function resetAllContacts(): void {
    for (const c of activeChars.values()) clearTimeout(c.holdTimer);
    activeChars.clear();
    syncActiveCharVisual();
    shiftHeld = false;
    shiftChordUsed = false;
    ctrlHeld = false;
    ctrlChordUsed = false;
    alt = false;
    altHeld = false;
    altChordUsed = false;
    lettersRef?.clearNub();
    numRowRef?.reset();
    symbolRef?.reset();
    bottomRef?.reset();
    resetEpoch += 1;
  }

  function dismissKeyboard(): void {
    flush();
    resetAllContacts();
    onhide();
  }

  function consumeOnceShift(): void {
    if (shift === 'once') shift = 'off';
  }

  function emitCtrlChar(latin: string): void {
    flush();
    spendModifiers();
    onkey(`C-${latin}`);
    consumeOnceShift();
  }

  function emitAltChar(entry: ActiveChar): void {
    flush();
    spendModifiers();
    const shown = displayOf(entry.key, { shiftActive, forceShift: entry.swipedUp, altIndex: entry.altIndex, chordShift: entry.chordShift });
    const raw = entry.key.latin && JAMO.test(shown)
      ? (entry.swipedUp || shiftActive || entry.chordShift ? entry.key.latin.toUpperCase() : entry.key.latin)
      : shown;
    ontext(`\x1b${raw}`, false);
    alt = false;
    consumeOnceShift();
  }

  function emitChar(entry: ActiveChar): void {
    if (disabled) return;
    if ((ctrlActive || entry.chordCtrl) && entry.key.latin) {
      emitCtrlChar(entry.key.latin);
      return;
    }
    if (altActive || entry.chordAlt) {
      emitAltChar(entry);
      return;
    }
    const ch = displayOf(entry.key, {
      shiftActive,
      forceShift: entry.swipedUp,
      altIndex: entry.altIndex,
      chordShift: entry.chordShift,
    });
    spendModifiers();
    // One that is armed is applied where the text goes out.
    emitText(ctrlHeld || entry.chordCtrl ? controlText(ch) : ch);
    consumeOnceShift();
  }

  function emitText(ch: string): void {
    if (lang === 'ko' && JAMO.test(ch)) {
      const step = composer.input(ch);
      if (step.commit) ontext(step.commit, true);
      oncompose(step.composing);
      return;
    }
    flush();
    ontext(ch, false);
  }

  function syncActiveCharVisual(): void {
    let latest: ActiveChar | null = null;
    for (const entry of activeChars.values()) {
      if (isPendingChar(entry)) latest = entry;
    }
    const isDown = Boolean(latest && latest.axis === 'down' && latest.swipedUp);
    charState = {
      id: latest?.id ?? '',
      popId: showCharPopup(latest, isDown) && latest ? latest.id : '',
      shiftedId: latest?.swipedUp ? latest.id : '',
      downId: isDown && latest ? latest.id : '',
      altIndex: latest?.altIndex ?? 0,
    };
  }

  function commitActiveChars(modifier = false): void {
    for (const prev of activeChars.values()) {
      // The arrows a held key has brought up take modifiers, and are no letter.
      if (!isPendingChar(prev) || (modifier && prev.nubZone && prev.held)) continue;
      clearTimeout(prev.holdTimer);
      prev.committed = true;
      emitChar(prev);
    }
  }

  /** Whatever a finger still holds comes before the key, or the modifier, that is pressed now. */
  function settle(modifier = false): void {
    held.settle();
    commitActiveChars(modifier);
  }

  /** A modifier that was held with another key is not armed for the next one when it is let go. */
  function spendModifiers(): void {
    if (shiftHeld) shiftChordUsed = true;
    if (ctrlHeld) ctrlChordUsed = true;
    if (altHeld) altChordUsed = true;
  }

  function charDown(id: string, key: KeySpec, scrollTarget: ScrollTarget): (e: PointerEvent) => void {
    return (e: PointerEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (disabled) return;
      settle();
      const target = e.currentTarget as HTMLElement | null;
      try { target?.setPointerCapture(e.pointerId); } catch { /* synthetic pointer */ }
      spendModifiers();
      const keyHeight = target?.getBoundingClientRect().height || 41;
      const startSnap = scrollTarget === 'math'
        ? (symbolRef?.getMathPage() ?? mathPage)
        : (numRowRef?.getSnapIndex() ?? 1);
      const entry: ActiveChar = {
        id, key, scrollTarget,
        nubZone: lettersRef?.isNearNub(e, key, keyHeight) ?? false,
        startX: e.clientX, startY: e.clientY, keyHeight, startSnap,
        axis: 'pending', held: false, holdTimer: undefined, swipedUp: false, altIndex: 0,
        cancelled: false, committed: false, chordShift: shiftHeld, chordCtrl: ctrlHeld, chordAlt: altHeld, nubDir: null,
      };
      entry.holdTimer = setTimeout(() => {
        if (activeChars.get(e.pointerId) !== entry || !isPendingChar(entry)) return;
        entry.held = true;
        if (entry.nubZone && entry.axis === 'pending') lettersRef?.showNubHud();
        syncActiveCharVisual();
      }, POPUP_DELAY_MS);
      activeChars.set(e.pointerId, entry);
      syncActiveCharVisual();
    };
  }

  function hasCharSwipeUp(key: KeySpec): boolean {
    return Boolean(key.alts || (key.shift && !shiftActive));
  }

  function moveCharNub(pointerId: number, entry: ActiveChar, dx: number, dy: number): void {
    if (!lettersRef) return;
    const prevAxis = entry.axis;
    const res = lettersRef.moveNubFromChar({
      dx,
      dy,
      prevDir: entry.nubDir,
      keyHeight: entry.keyHeight,
      alreadyNub: prevAxis === 'nub',
      getDir: () => (activeChars.get(pointerId) === entry ? entry.nubDir : null),
    });
    // Drawn aside, but to no arrow: a miss, and no letter. A finger that rests is never quite still.
    entry.cancelled = !res.engaged && Math.hypot(dx, dy) >= 8;
    if (!res.engaged) return;
    if (prevAxis !== 'nub') {
      clearTimeout(entry.holdTimer);
      entry.axis = 'nub';
      entry.held = false;
      entry.swipedUp = false;
      syncActiveCharVisual();
    }
    entry.nubDir = res.dir;
  }

  function moveHeldChar(entry: ActiveChar, clientY: number, dx: number, dy: number): boolean {
    const kh = entry.keyHeight;
    if (swipeUpCancelled(dx, dy, kh)) {
      entry.cancelled = true;
      clearTimeout(entry.holdTimer);
      syncActiveCharVisual();
      return true;
    }
    if (swipeUpShift(entry.startY, clientY, false, kh) && hasCharSwipeUp(entry.key)) {
      entry.axis = 'up';
    } else if (swipeDownFirst(entry.startY, clientY, false, kh) && hasCharSwipeUp(entry.key)) {
      entry.axis = 'down';
    } else if (middleDragAxis(dx, dy, kh) === 'down') {
      entry.axis = 'dismiss';
      entry.committed = true;
      dismissKeyboard();
      return true;
    }
    return false;
  }

  function resolveCharAxis(entry: ActiveChar, clientY: number, dx: number, dy: number): boolean {
    if (entry.nubZone && !entry.held && Math.hypot(dx, dy) >= 12) {
      entry.nubZone = false;
      clearTimeout(entry.holdTimer);
    }
    const canStack = hasCharSwipeUp(entry.key);
    const nextAxis = middleDragAxis(dx, dy, entry.keyHeight);
    if (!entry.held && !entry.swipedUp && entry.scrollTarget !== null && nextAxis === 'horizontal') {
      clearTimeout(entry.holdTimer);
      entry.axis = 'horizontal';
      if (entry.scrollTarget === 'num') numRowRef?.beginDrag();
      else symbolRef?.beginMathDrag();
      syncActiveCharVisual();
      return false;
    }
    if (nextAxis === 'up' && canStack) {
      entry.axis = 'up';
    } else if (canStack && swipeDownFirst(entry.startY, clientY, false, entry.keyHeight) && Math.abs(dy) >= Math.abs(dx)) {
      entry.axis = 'down';
    } else if (nextAxis === 'down') {
      entry.axis = 'dismiss';
      entry.committed = true;
      dismissKeyboard();
      return true;
    }
    return false;
  }

  function updateStackedChar(entry: ActiveChar, clientY: number, dx: number, dy: number): void {
    const kh = entry.keyHeight;
    const prevAxis = entry.axis;
    if (entry.axis === 'up' || entry.axis === 'down') {
      entry.axis = flipVerticalAxis(entry.axis, entry.startY, clientY, kh);
    }
    const altCount = entry.key.alts?.length ?? 0;
    const { next, nextAlt } = evalVerticalStack({
      axis: entry.axis,
      startY: entry.startY,
      clientY,
      wasSwiped: entry.swipedUp,
      altCount,
      kh,
    });
    const nextCancelled = (next || entry.held) && swipeUpCancelled(dx, dy, kh, entry.axis === 'up' ? Math.max(1, altCount) : 0);
    if (entry.axis === prevAxis && next === entry.swipedUp && nextAlt === entry.altIndex && nextCancelled === entry.cancelled) return;
    entry.swipedUp = next;
    entry.altIndex = nextAlt;
    entry.cancelled = nextCancelled;
    syncActiveCharVisual();
  }

  function updateCharVertical(entry: ActiveChar, clientY: number, dx: number, dy: number): void {
    if (hasCharSwipeUp(entry.key)) { updateStackedChar(entry, clientY, dx, dy); return; }
    const kh = entry.keyHeight;
    if (!entry.cancelled && (swipeUpCancelled(dx, dy, kh) || Math.abs(dy) >= Math.max(28, kh * 0.7))) {
      entry.cancelled = true;
      clearTimeout(entry.holdTimer);
      syncActiveCharVisual();
    }
  }

  function charMove(e: PointerEvent): void {
    const entry = activeChars.get(e.pointerId);
    if (!entry || entry.committed) return;
    e.preventDefault();
    const dx = e.clientX - entry.startX;
    const dy = e.clientY - entry.startY;
    if (shouldUseCharNub(entry)) {
      moveCharNub(e.pointerId, entry, dx, dy);
      return;
    }
    if (entry.held && entry.axis === 'pending' && moveHeldChar(entry, e.clientY, dx, dy)) return;
    if (entry.axis === 'pending' && resolveCharAxis(entry, e.clientY, dx, dy)) return;
    if (entry.axis === 'horizontal') {
      if (entry.scrollTarget === 'math') symbolRef?.dragMath(entry.startSnap, dx);
      else numRowRef?.drag(entry.startSnap, dx);
      return;
    }
    updateCharVertical(entry, e.clientY, dx, dy);
  }

  function releaseActiveChar(pointerId: number, onRelease: (entry: ActiveChar, isNub: boolean) => void): void {
    const entry = activeChars.get(pointerId);
    if (!entry) return;
    clearTimeout(entry.holdTimer);
    activeChars.delete(pointerId);
    const isNub = entry.axis === 'nub' || (entry.nubZone && entry.held);
    onRelease(entry, entry.axis === 'nub');
    if (isNub) lettersRef?.clearNub();
    syncActiveCharVisual();
  }

  function charUp(e: PointerEvent): void {
    releaseActiveChar(e.pointerId, (entry, isNub) => {
      e.preventDefault();
      if (entry.axis === 'horizontal') {
        const dx = e.clientX - entry.startX;
        if (entry.scrollTarget === 'math') symbolRef?.endMathDrag(entry.startSnap, dx);
        else numRowRef?.endDrag(entry.startSnap, dx);
      } else if (!isNub && !entry.committed && !entry.cancelled && entry.axis !== 'dismiss') {
        emitChar(entry);
      }
    });
  }

  function charCancel(e: PointerEvent): void {
    releaseActiveChar(e.pointerId, (entry) => {
      if (entry.axis === 'horizontal') {
        if (entry.scrollTarget === 'math') symbolRef?.cancelMathDrag();
        else numRowRef?.cancelDrag();
      }
    });
  }

  const charHandlers: CharHandlers = { down: charDown, move: charMove, up: charUp, cancel: charCancel };

  function fireArrow(dir: Direction): unknown {
    if (disabled) return;
    settle(true);
    flush();
    spendModifiers();
    return onkey(shiftActive ? `S-${dir}` : dir);
  }

  function pressEsc(): void {
    flush();
    if (control) { oncontrol(); return; }
    onkey('Escape');
  }

  function pressBackspace(): unknown {
    if (disabled) return;
    commitActiveChars();
    spendModifiers();
    if (altActive) {
      flush();
      ontext('\x1b\x7f', false);
      alt = false;
      return;
    }
    if (composer.composing()) {
      const step = composer.backspace();
      if (step.handled) { oncompose(step.composing); return; }
    }
    return onkey('BSpace');
  }

  // The finger may still be on the letter before.
  function pressEnter(): void {
    if (disabled) return;
    commitActiveChars();
    flush();
    spendModifiers();
    if (altActive) {
      ontext('\x1b\r', false);
      alt = false;
      return;
    }
    onkey('Enter');
  }

  function pressSpace(): void {
    commitActiveChars();
    flush();
    spendModifiers();
    if (ctrlHeld) { onkey('C-Space'); return; }
    ontext(altActive ? '\x1b ' : ' ', false);
    alt = false;
  }
  function pressCtrl(): void { if (!disabled) { flush(); oncontrol(); } }
  function pressAlt(): void { if (!disabled) alt = !alt; }

  function pressShift(): void {
    if (disabled) return;
    const now = performance.now();
    if (lang === 'en') {
      if (shift === 'off') { shift = 'once'; lastShiftTap = now; }
      else if (shift === 'once' && now - lastShiftTap < 350) shift = 'caps';
      else shift = 'off';
    } else {
      shift = shift === 'off' ? 'once' : 'off';
    }
  }

  function clearActiveChars(): void {
    let hadNub = false;
    for (const c of activeChars.values()) {
      clearTimeout(c.holdTimer);
      if (c.axis === 'nub') hadNub = true;
    }
    activeChars.clear();
    if (hadNub) lettersRef?.clearNub();
    symbolRef?.cancelMathDrag();
    syncActiveCharVisual();
  }

  function openMode(next: PanelMode): void {
    if (disabled) return;
    settle();
    clearActiveChars();
    flush();
    mode = next;
    shift = 'off';
    if (next === 'emoji') requestAnimationFrame(() => symbolRef?.syncEmojiSnap());
    else if (next === 'math') requestAnimationFrame(() => { numRowRef?.syncSnap(); symbolRef?.syncMathSnap(); });
    else requestAnimationFrame(() => numRowRef?.syncSnap());
  }

  function pressLangKey(): void {
    if (disabled) return;
    if (mode !== 'text') { openMode('text'); return; }
    settle();
    clearActiveChars();
    flush();
    lang = lang === 'ko' ? 'en' : 'ko';
    shift = 'off';
    try { localStorage.setItem(STORAGE_KEY, lang); } catch { /* ignore storage errors */ }
  }

  function emitEmoji(emoji: string): void { flush(); ontext(emoji, false); }

  $effect(() => { if (disabled) untrack(resetAllContacts); });
  onDestroy(() => { resetAllContacts(); composer.reset(); oncompose(''); });
</script>

{#snippet shiftKey()}
  <VkbModButton
    label={shift === 'caps' ? '⇪' : '⇧'}
    ariaLabel={shift === 'caps' ? 'Caps Lock · swipe up for Escape / Tab / Shift+Tab' : 'Shift · swipe up for Escape / Tab / Shift+Tab'}
    extraClass="vkb-shift"
    on={shiftActive}
    ariaPressed={shiftActive}
    alts={SHIFT_ALTS}
    hintText="⎋⇥⇤"
    topLabel="esc"
    popAlign="left"
    chordUsed={shiftChordUsed}
    {disabled}
    {resetEpoch}
    onaction={pressShift}
    onholdchange={handleShiftHold}
    ondismiss={dismissKeyboard}
    onpopchange={handlePopChange}
  />
{/snippet}

{#snippet bsKey()}
  <VkbBackspace {disabled} {held} {resetEpoch} onbackspace={pressBackspace} onpopchange={handlePopChange} />
{/snippet}

<div class="vkb" class:vkb-nub-mode={nubHudOpen} class:vkb-arc-mode={arcOpen} role="group" aria-label="Virtual keyboard" onpointerdown={(e) => { e.preventDefault(); }} onselectstart={(e) => { e.preventDefault(); }}>
  <VkbNumRow
    bind:this={numRowRef}
    hidden={mode === 'emoji'}
    {disabled} {ready} {shiftActive} {popupOpen} {charState} {charHandlers} {resetEpoch}
    {oncopy} {onpaste} {onkey} onflush={() => { settle(); flush(); }} ondismiss={dismissKeyboard} onpopchange={handlePopChange}
  />
  <VkbSymbolPanel
    bind:this={symbolRef}
    {mode} {disabled} {ready} {shiftActive} bind:emojiPage bind:mathPage {charState} {charHandlers}
    onemoji={emitEmoji} ondismiss={dismissKeyboard} {shiftKey} {bsKey}
  />
  <VkbLetters
    bind:this={lettersRef}
    hidden={mode !== 'text'}
    {rows} {shiftActive} {charState} {charHandlers} {disabled} bind:nubHudOpen
    onarrow={fireArrow} {shiftKey} {bsKey}
  />
  <VkbBottomRow
    bind:this={bottomRef}
    {mode} {langKeyLabel} langAlts={LANG_ALTS} {emojiPage} {mathPage}
    {ctrlActive} {ctrlChordUsed} {altActive} {altChordUsed} {shiftActive} {charState} {charHandlers} {disabled} {held} {resetEpoch}
    onlang={pressLangKey} onctrl={pressCtrl} onctrlhold={handleCtrlHold} onalt={pressAlt} onalthold={handleAltHold}
    onspace={pressSpace} {onmenu} onarcchange={(open) => { arcOpen = open; }} onenter={pressEnter} onbackspace={pressBackspace}
    onemojitab={(pi) => symbolRef?.jumpEmojiPage(pi)} ondismiss={dismissKeyboard} onpopchange={handlePopChange}
  />
</div>
