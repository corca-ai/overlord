// The extensions of the host as they are switched and filled in: one change after another, and
// nothing typed is lost to an answer that comes late.
import { fetchCapabilities, reloadExtensions, updateExtensionConfig, type PublicExtension } from './extensions';
import { errorMessage } from './protocol';

type Change = () => Promise<{ extensions: PublicExtension[] }>;
export interface FieldOf {
  ext: PublicExtension;
  key: string;
  secret: boolean;
}

export class ExtensionSettings {
  extensions = $state<PublicExtension[]>([]);
  error = $state('');
  /** Why a field was not saved, by its name. */
  private refused = $state<Record<string, string>>({});
  /** What is typed and not saved yet, which no answer of the host replaces. */
  private typing = $state<Record<string, string>>({});
  /** Changes go one after another. Disabled meanwhile, a control would swallow the very click that left a field. */
  private last: Promise<unknown> = Promise.resolve();
  private asked = 0;

  async load(): Promise<void> {
    const own = ++this.asked;
    try {
      const { extensions } = await fetchCapabilities();
      if (own !== this.asked) return;
      this.extensions = extensions;
      this.error = '';
    } catch (e) {
      if (own === this.asked) this.error = errorMessage(e);
    }
  }

  private queue(change: Change): Promise<string> {
    const run = this.last.then(() => this.make(change));
    this.last = run;
    return run;
  }

  /** Why it failed; '' when it did not. */
  private async make(change: Change): Promise<string> {
    const own = ++this.asked;
    try {
      const { extensions } = await change();
      if (own === this.asked) this.extensions = extensions;
      return '';
    } catch (e) {
      return errorMessage(e);
    }
  }

  async reload(): Promise<void> {
    this.error = await this.queue(() => reloadExtensions());
  }

  private now(ext: PublicExtension): PublicExtension {
    return this.extensions.find((e) => e.id === ext.id) ?? ext;
  }

  async toggle(ext: PublicExtension): Promise<void> {
    // As it is once the changes before this one are through.
    this.error = await this.queue(() => updateExtensionConfig({ id: ext.id, enabled: !this.now(ext).enabled }));
  }

  private name({ ext, key }: FieldOf): string {
    return `${ext.id} ${key}`;
  }
  why(field: FieldOf): string {
    return this.refused[this.name(field)] ?? '';
  }
  typed(field: FieldOf): string | undefined {
    return this.typing[this.name(field)];
  }
  type(field: FieldOf, text: string): void {
    this.typing[this.name(field)] = text;
  }

  async save(field: FieldOf, value: string | boolean | number | null): Promise<boolean> {
    const { ext, key, secret } = field;
    const patch = secret ? { id: ext.id, secrets: { [key]: String(value) } } : { id: ext.id, config: { [key]: value } };
    const why = await this.queue(() => updateExtensionConfig(patch));
    this.refused[this.name(field)] = why;
    return !why;
  }

  private async saveTyped(field: FieldOf, text: string, value: string | number | null): Promise<void> {
    const name = this.name(field);
    this.typing[name] = text;
    // An emptied secret is kept as it was.
    if (field.secret && (value === '' || value === null)) return;
    if ((await this.save(field, value)) && this.typing[name] === text) delete this.typing[name];
  }

  /** What the box shows afterwards, which is what it showed before if the choice was refused. */
  async check(field: FieldOf, checked: boolean): Promise<boolean> {
    if (await this.save(field, checked)) return checked;
    return this.now(field.ext).config[field.key]?.value === true;
  }

  async write(field: FieldOf, text: string): Promise<void> {
    await this.saveTyped(field, text, text);
  }

  async count(field: FieldOf, text: string, bad = false): Promise<void> {
    // What is no number reads as empty from the browser's own field, and as it is from Overlord's keyboard.
    if (bad || !Number.isFinite(Number(text))) {
      this.refused[this.name(field)] = 'Not a number';
      return;
    }
    // Without a value the extension goes by its own default.
    await this.saveTyped(field, text, text.trim() ? Number(text) : null);
  }
}
