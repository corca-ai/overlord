// What is dictated to a terminal, from the first word to the text that is sent. It outlasts the composer
// that shows it: who goes to another terminal finds it as it was, with what was recognized meanwhile.
import { errorMessage } from './protocol';
import { applyComposerKey, applyComposerText, type EditResult, type VoiceTarget } from './voice';
import { mergeStreamText, startVoiceStream, takeLate, type VoiceStreamHandle } from './voice-stream';

interface Studio {
  /** Asked once the microphone is wanted: who can listen now. */
  targets: () => Promise<VoiceTarget[]>;
  /** What helps to recognize the words. */
  hints: () => { language: string; context: string };
  /** The keyboard hands over the syllable it is composing. */
  flush: () => void;
}
/** A recording that is over, while its last words are recognized. */
interface Take {
  /** What stood before it. */
  prefix: string;
  /** What there was when the terminal was left, if it was. */
  left: string | null;
}

const duration = (sec: number): string => `${Math.floor(sec / 60)}:${String(sec % 60).padStart(2, '0')}`;

export class Dictation {
  phase = $state<'idle' | 'recording' | 'finalizing'>('idle');
  draft = $state('');
  caret = $state<readonly [start: number, end: number]>([0, 0]);
  composing = $state('');
  status = $state('');
  error = $state('');
  /** The microphone is on. */
  hearing = $state(false);
  private host = $state('');
  private seconds = $state(0);
  /** The draft was changed otherwise than in the field that shows it. */
  onedit: (focus: boolean) => void = () => {};
  private prefix = '';
  private take: Take | null = null;
  private stream: VoiceStreamHandle | null = null;
  private timer: ReturnType<typeof setInterval> | undefined;
  /** Which recording is heard, so that nothing of an earlier one is. */
  private recording = 0;
  private readonly studio: Studio;

  constructor(studio: Studio) {
    this.studio = studio;
  }

  readonly label = $derived.by(() => {
    if (!this.hearing) return 'Starting the microphone…';
    const time = duration(this.seconds);
    return this.host ? `Live (${this.host}) ${time}` : `Listening, connecting… ${time}`;
  });

  private edit({ value, caret }: EditResult, focus = false): void {
    this.draft = value;
    this.caret = [caret, caret];
    this.onedit(focus);
  }

  private toEnd(value: string, focus = false): void {
    this.edit({ value, caret: value.length }, focus);
  }

  /** The field that shows the draft was typed into, or its caret was moved. */
  shown(value: string, start: number, end: number): void {
    this.draft = value;
    this.caret = [start, end];
  }

  // What is recognized replaces all that was said since the recording began, and would take
  // an edit with it.
  readonly text = (value: string): void => {
    if (this.phase !== 'idle') return;
    this.composing = '';
    this.edit(applyComposerText(this.draft, this.caret, value), true);
  };

  /** False once it is given up by Escape. */
  key(key: string): boolean {
    if (key === 'Escape') return false;
    if (this.phase !== 'idle') return true;
    this.composing = '';
    const edited = applyComposerKey(this.draft, this.caret, key);
    if (edited && edited !== 'cancel') this.edit(edited, true);
    return true;
  }

  compose(value: string): void {
    if (this.phase !== 'idle') return;
    this.composing = value;
    if (value) this.onedit(true);
  }

  private startOver(): void {
    this.error = this.status = this.host = this.composing = '';
    this.hearing = false;
    this.seconds = 0;
  }

  readonly record = (): void => {
    if (this.phase !== 'idle') return;
    // The syllable being composed belongs before what is about to be said.
    this.studio.flush();
    this.startOver();
    this.prefix = this.draft;
    this.phase = 'recording';
    const own = ++this.recording;
    const heard =
      <T extends unknown[]>(act: (...args: T) => void) =>
      (...args: T): void => {
        if (own === this.recording) act(...args);
      };
    this.listen(heard);
  };

  private listen(heard: <T extends unknown[]>(act: (...args: T) => void) => (...args: T) => void): void {
    this.stream = startVoiceStream(this.studio.targets, this.studio.hints(), {
      onHearing: heard(() => {
        this.hearing = true;
        this.timer = setInterval(() => {
          this.seconds += 1;
        }, 1000);
      }),
      onReady: heard((host) => (this.host = host)),
      onPartial: heard((words) => {
        this.toEnd(mergeStreamText(this.prefix, words));
      }),
      onError: heard((message) => (this.error = message)),
      onLost: heard((message) => void this.lost(message)),
      onFailed: heard((e) => {
        this.stop();
        this.rest();
        this.error = errorMessage(e);
      }),
    });
  }

  private async lost(message: string): Promise<void> {
    await this.finish();
    if (this.phase === 'idle') this.error = message;
  }

  /** The recording is over; its stream is for whoever finishes it. */
  private stop(): VoiceStreamHandle | null {
    const { stream } = this;
    this.recording++;
    this.stream = null;
    clearInterval(this.timer);
    return stream;
  }

  /** Back to typing. What the keyboard was composing meanwhile goes the way of all that was typed then. */
  private rest(): void {
    if (this.phase === 'idle') return;
    this.studio.flush();
    this.phase = 'idle';
  }

  private cancel(): void {
    this.stop()?.cancel();
    this.rest();
  }

  /** Nothing more is said: the rest of the words comes. */
  readonly finish = async (): Promise<void> => {
    if (this.phase !== 'recording') return;
    // Without a microphone nothing was said yet.
    if (!this.hearing) {
      this.cancel();
      return;
    }
    const stream = this.stop(),
      take: Take = { prefix: this.prefix, left: null };
    this.take = take;
    this.phase = 'finalizing';
    this.error = '';
    this.status = 'Finalizing…';
    try {
      const { text, host, elapsedMs, incomplete } = await stream!.finish();
      this.recognized(take, mergeStreamText(take.prefix, text));
      if (this.take !== take) return;
      this.status = `${host} · ${(elapsedMs / 1000).toFixed(2)}s`;
      if (incomplete) this.error = 'Some speech may be missing: check the text';
    } catch (e) {
      if (this.take !== take) return;
      this.error = errorMessage(e);
      this.status = '';
    }
    this.take = null;
    this.rest();
  };

  private recognized(take: Take, words: string): void {
    if (this.take === take) this.toEnd(words, true);
    else if (take.left !== null) {
      // Somebody left and may be back, and dictating more behind it.
      this.prefix = takeLate(this.prefix, take.left, words.trim());
      this.toEnd(takeLate(this.draft, take.left, words.trim()));
    }
  }

  /** Another terminal comes to the front: what is not sent waits here. */
  leave(): void {
    const { take } = this;
    this.take = null;
    this.stop()?.cancel();
    this.phase = 'idle';
    this.composing = '';
    const left = this.draft.trim();
    this.shown(left, left.length, left.length);
    if (take) take.left = left;
  }

  /** Sent, or given up. The next words begin anew. */
  end(): string {
    this.studio.flush();
    const words = (this.draft + this.composing).trim();
    this.take = null;
    this.cancel();
    this.startOver();
    this.shown('', 0, 0);
    return words;
  }
}

/** The dictations of a page, one for each terminal, and which of them is open. */
export class Dictations {
  private at = $state('');
  private readonly all = new Map<string, Dictation>();
  private readonly studio: Studio;

  constructor(studio: Studio) {
    this.studio = studio;
  }

  /** The one that is open, if it is that of the terminal in front. Left open, it would turn on
   *  the microphone, or send what was said, in the next terminal. */
  of(terminal: string): Dictation | null {
    return terminal !== '' && this.at === terminal ? (this.all.get(terminal) ?? null) : null;
  }

  open(terminal: string): void {
    if (this.at === terminal) return;
    this.front('');
    const dictation = this.all.get(terminal) ?? new Dictation(this.studio);
    this.all.set(terminal, dictation);
    this.at = terminal;
    dictation.record();
  }

  /** Whatever the keyboard is composing belongs to it, not to the terminal that gets the keys next. */
  end(): string {
    const words = this.all.get(this.at)?.end() ?? '';
    this.all.delete(this.at);
    this.at = '';
    return words;
  }

  /** This terminal is in front, or none. */
  front(terminal: string): void {
    if (this.at === terminal) return;
    this.all.get(this.at)?.leave();
    this.at = '';
  }
}
