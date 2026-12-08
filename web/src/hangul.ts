// Korean 2-bulsik (두벌식) Hangul composition automaton.
// Pure state machine: converts individual jamo keystrokes into committed text
// and a single live composing syllable/jamo, with full compound vowel, compound
// final consonant (겹받침), syllable splitting (도깨비불), and stepwise backspace.

const CHOSEONG = [
  'ㄱ',
  'ㄲ',
  'ㄴ',
  'ㄷ',
  'ㄸ',
  'ㄹ',
  'ㅁ',
  'ㅂ',
  'ㅃ',
  'ㅅ',
  'ㅆ',
  'ㅇ',
  'ㅈ',
  'ㅉ',
  'ㅊ',
  'ㅋ',
  'ㅌ',
  'ㅍ',
  'ㅎ',
] as const;
const JUNGSEONG = [
  'ㅏ',
  'ㅐ',
  'ㅑ',
  'ㅒ',
  'ㅓ',
  'ㅔ',
  'ㅕ',
  'ㅖ',
  'ㅗ',
  'ㅘ',
  'ㅙ',
  'ㅚ',
  'ㅛ',
  'ㅜ',
  'ㅝ',
  'ㅞ',
  'ㅟ',
  'ㅠ',
  'ㅡ',
  'ㅢ',
  'ㅣ',
] as const;
const JONGSEONG = [
  '',
  'ㄱ',
  'ㄲ',
  'ㄳ',
  'ㄴ',
  'ㄵ',
  'ㄶ',
  'ㄷ',
  'ㄹ',
  'ㄺ',
  'ㄻ',
  'ㄼ',
  'ㄽ',
  'ㄾ',
  'ㄿ',
  'ㅀ',
  'ㅁ',
  'ㅂ',
  'ㅄ',
  'ㅅ',
  'ㅆ',
  'ㅇ',
  'ㅈ',
  'ㅊ',
  'ㅋ',
  'ㅌ',
  'ㅍ',
  'ㅎ',
] as const;

const CHO_INDEX = new Map<string, number>(CHOSEONG.map((c, i) => [c, i]));
const JUNG_INDEX = new Map<string, number>(JUNGSEONG.map((c, i) => [c, i]));
const JONG_INDEX = new Map<string, number>(JONGSEONG.map((c, i): [string, number] => [c, i]).filter(([, i]) => i > 0));

const COMBINE_JUNG = new Map<string, number>([
  ['8,0', 9], // ㅗ + ㅏ = ㅘ
  ['8,1', 10], // ㅗ + ㅐ = ㅙ
  ['8,20', 11], // ㅗ + ㅣ = ㅚ
  ['13,4', 14], // ㅜ + ㅓ = ㅝ
  ['13,5', 15], // ㅜ + ㅔ = ㅞ
  ['13,20', 16], // ㅜ + ㅣ = ㅟ
  ['18,20', 19], // ㅡ + ㅣ = ㅢ
]);
const SPLIT_JUNG = new Map<number, [number, number]>(
  [...COMBINE_JUNG.entries()].map(([k, v]) => {
    const [a, b] = k.split(',').map(Number) as [number, number];
    return [v, [a, b]];
  }),
);

const COMBINE_JONG = new Map<string, number>([
  ['1,19', 3], // ㄱ + ㅅ = ㄳ
  ['4,22', 5], // ㄴ + ㅈ = ㄵ
  ['4,27', 6], // ㄴ + ㅎ = ㄶ
  ['8,1', 9], // ㄹ + ㄱ = ㄺ
  ['8,16', 10], // ㄹ + ㅁ = ㄻ
  ['8,17', 11], // ㄹ + ㅂ = ㄼ
  ['8,19', 12], // ㄹ + ㅅ = ㄽ
  ['8,25', 13], // ㄹ + ㅌ = ㄾ
  ['8,26', 14], // ㄹ + ㅍ = ㄿ
  ['8,27', 15], // ㄹ + ㅎ = ㅀ
  ['17,19', 18], // ㅂ + ㅅ = ㅄ
]);
const SPLIT_JONG = new Map<number, [number, number]>(
  [...COMBINE_JONG.entries()].map(([k, v]) => {
    const [a, b] = k.split(',').map(Number) as [number, number];
    return [v, [a, b]];
  }),
);

function syllable(cho: number, jung: number, jong: number): string {
  return String.fromCharCode(0xac00 + cho * 21 * 28 + jung * 28 + jong);
}

interface HangulStep {
  commit: string;
  composing: string;
}

interface HangulBackspace {
  composing: string;
  handled: boolean;
}

export interface HangulComposer {
  input: (jamo: string) => HangulStep;
  backspace: () => HangulBackspace;
  flush: () => string;
  reset: () => void;
  composing: () => string;
}

class HangulAutomaton {
  private cho: number | null = null;
  private jung: number | null = null;
  private jong: number | null = null;

  composing = (): string => {
    if (this.cho !== null && this.jung !== null) return syllable(this.cho, this.jung, this.jong ?? 0);
    if (this.cho !== null) return CHOSEONG[this.cho]!;
    if (this.jung !== null) return JUNGSEONG[this.jung]!;
    return '';
  };

  reset = (): void => {
    this.cho = null;
    this.jung = null;
    this.jong = null;
  };

  flush = (): string => {
    const text = this.composing();
    this.reset();
    return text;
  };

  private appendJongseong(c: number, jamo: string): HangulStep {
    const j = JONG_INDEX.get(jamo);
    if (this.jong === null && j !== undefined) {
      this.jong = j;
      return { commit: '', composing: this.composing() };
    }
    if (this.jong !== null && j !== undefined) {
      const combined = COMBINE_JONG.get(`${this.jong},${j}`);
      if (combined !== undefined) {
        this.jong = combined;
        return { commit: '', composing: this.composing() };
      }
    }
    const commit = syllable(this.cho!, this.jung!, this.jong ?? 0);
    this.cho = c;
    this.jung = null;
    this.jong = null;
    return { commit, composing: this.composing() };
  }

  private inputConsonant(c: number, jamo: string): HangulStep {
    if (this.jung === null) {
      const commit = this.cho !== null ? CHOSEONG[this.cho]! : '';
      this.cho = c;
      return { commit, composing: this.composing() };
    }
    if (this.cho === null) {
      const commit = JUNGSEONG[this.jung]!;
      this.cho = c;
      this.jung = null;
      return { commit, composing: this.composing() };
    }
    return this.appendJongseong(c, jamo);
  }

  private splitSyllableWithVowel(v: number): HangulStep {
    // Syllable split (도깨비불): move final consonant (or second half of compound) to next choseong.
    const [commitJong, nextJong] = SPLIT_JONG.get(this.jong!) ?? [0, this.jong!];
    const commit = syllable(this.cho!, this.jung!, commitJong);
    this.cho = CHO_INDEX.get(JONGSEONG[nextJong]!) ?? null;
    this.jung = v;
    this.jong = null;
    return { commit, composing: this.composing() };
  }

  private inputVowel(v: number): HangulStep {
    if (this.jung === null) {
      this.jung = v;
      return { commit: '', composing: this.composing() };
    }
    if (this.cho !== null && this.jong !== null) return this.splitSyllableWithVowel(v);
    const combined = COMBINE_JUNG.get(`${this.jung},${v}`);
    if (combined !== undefined) {
      this.jung = combined;
      return { commit: '', composing: this.composing() };
    }
    const commit = this.cho !== null ? syllable(this.cho, this.jung, 0) : JUNGSEONG[this.jung]!;
    this.cho = null;
    this.jung = v;
    return { commit, composing: this.composing() };
  }

  input = (jamo: string): HangulStep => {
    const c = CHO_INDEX.get(jamo);
    if (c !== undefined) return this.inputConsonant(c, jamo);
    const v = JUNG_INDEX.get(jamo);
    if (v !== undefined) return this.inputVowel(v);
    // Non-jamo character: flush any composing syllable and commit the character directly.
    const commit = this.flush() + jamo;
    return { commit, composing: '' };
  };

  backspace = (): HangulBackspace => {
    if (this.jong !== null) {
      const split = SPLIT_JONG.get(this.jong);
      this.jong = split ? split[0] : null;
      return { composing: this.composing(), handled: true };
    }
    if (this.jung !== null) {
      const split = SPLIT_JUNG.get(this.jung);
      this.jung = split ? split[0] : null;
      return { composing: this.composing(), handled: true };
    }
    if (this.cho !== null) {
      this.cho = null;
      return { composing: '', handled: true };
    }
    return { composing: '', handled: false };
  };
}

export function createHangulComposer(): HangulComposer {
  const automaton = new HangulAutomaton();
  return {
    input: automaton.input,
    backspace: automaton.backspace,
    flush: automaton.flush,
    reset: automaton.reset,
    composing: automaton.composing,
  };
}
