<script lang="ts">
  /**
   * Add or edit a swatch. The ink is one field with "Change"; photos can be
   * uploaded, added from a link or found on inkswatch.com, and cropped to 4:3.
   */
  import { untrack } from 'svelte';
  import { findInkswatch, photoUrl } from '../../../lib/api';
  import { familyName, inkFamily } from '../../../lib/color';
  import Button from '../../../lib/components/Button.svelte';
  import CropTool from '../../../lib/components/CropTool.svelte';
  import PhotoList from '../../../lib/components/PhotoList.svelte';
  import SearchPicker from '../../../lib/components/SearchPicker.svelte';
  import Sheet from '../../../lib/components/Sheet.svelte';
  import SuggestField from '../../../lib/components/SuggestField.svelte';
  import Swab from '../../../lib/components/Swab.svelte';
  import SwatchMedia from '../../../lib/components/SwatchMedia.svelte';
  import Switch from '../../../lib/components/Switch.svelte';
  import TextField from '../../../lib/components/TextField.svelte';
  import { croppedPixels, inkColor } from '../../../lib/photo-color';
  import { formatDate, inkMaker, toDateInput } from '../../../lib/format';
  import { newId } from '../../../lib/ids';
  import { summary, swabSheen } from '../../../lib/ink';
  import { suggestions } from '../../../lib/pen';
  import { rank } from '../../../lib/search';
  import { collection } from '../../../lib/stores/collection.svelte';
  import { describeError, ui } from '../../../lib/stores/ui.svelte';
  import type { Collection } from '../../../lib/types/Collection';
  import type { Ink } from '../../../lib/types/Ink';
  import type { Swatch } from '../../../lib/types/Swatch';

  let {
    data,
    swatch,
    inkId,
    onclose,
  }: {
    data: Collection;
    /** The swatch to edit; a new swatch when absent. */
    swatch?: Swatch;
    /** For a new swatch: the ink to start with. */
    inkId?: string;
    /** Called with the saved swatch, or nothing when cancelled. */
    onclose: (saved?: Swatch) => void;
  } = $props();

  function blank(): Swatch {
    return {
      id: newId('swatch'),
      ink_id: inkId && data.inks.some((i) => i.id === inkId) ? inkId : '',
      paper: '',
      nib: '',
      sampled_on: toDateInput(Date.now()),
      notes: '',
      notes_public: false,
      images: [],
      created_at: 0,
      updated_at: 0,
    };
  }

  const original = untrack(() => (swatch ? structuredClone($state.snapshot(swatch)) : blank()));
  let draft: Swatch = $state(structuredClone(original));
  let error = $state('');
  /** Photos on their way to the server; saving waits for them. */
  let uploading = $state(0);
  let picking = $state(untrack(() => !original.ink_id));
  /** The photo shown in the crop tool, if any. */
  let adjusting: string | undefined = $state();
  /** A color for the ink taken from the photo, saved along with the swatch. */
  let newColor = $state<{ inkId: string; color: string } | null>(null);

  const isNew = $derived(!swatch);
  const ink = $derived(data.inks.find((i) => i.id === draft.ink_id));
  /** The header names the swatch by its saved ink, not one being picked. */
  const savedName = $derived.by(() => {
    const saved = data.inks.find((i) => i.id === original.ink_id);
    return saved ? `${[saved.brand, saved.name].filter(Boolean).join(' ')} Swatch` : 'Swatch';
  });
  const others = $derived(data.swatches.filter((s) => s.id !== draft.id));
  const paperSuggestions = $derived(suggestions(others.map((s) => s.paper), [], 6));
  const nibSuggestions = $derived(suggestions(others.map((s) => s.nib), [], 6));
  const adjustIndex = $derived(draft.images.findIndex((image) => image.id === adjusting));
  const mainImage = $derived(draft.images.find((i) => i.primary) ?? draft.images[0]);
  /** Only for the ink it was taken for: choosing another one drops it. */
  const inkUpdate = $derived(newColor?.inkId === draft.ink_id ? newColor.color : null);
  const dirty = $derived(JSON.stringify($state.snapshot(draft)) !== JSON.stringify(original) || inkUpdate !== null);

  async function takeColor() {
    if (!ink || !mainImage) return;
    error = '';
    try {
      const color = inkColor(await croppedPixels(photoUrl(mainImage.path), mainImage, 4 / 3));
      if (color) newColor = { inkId: ink.id, color };
      else error = 'No ink found in the photo. Adjust it so the ink fills more of the frame.';
    } catch {
      error = 'The photo could not be read.';
    }
  }

  const unswatched = $derived.by(() => {
    const swatched = new Set(others.map((s) => s.ink_id));
    return data.inks.filter((i) => !swatched.has(i.id));
  });
  const searchInks = (query: string) =>
    rank(data.inks, (i) => [i.name, i.brand, i.line, familyName(inkFamily(i))], query);

  const lookup = $derived(
    ink
      ? {
          label: 'Find on inkswatch.com',
          find: async () => (await findInkswatch(`${ink.brand} ${ink.name}`)).image_url,
        }
      : undefined,
  );

  async function cancel() {
    if (
      (dirty || uploading > 0) &&
      !(await ui.confirm({
        title: 'Discard changes?',
        message: isNew ? 'This swatch has not been saved.' : 'Your changes to this swatch have not been saved.',
        confirm: 'Discard',
        danger: true,
      }))
    ) {
      return;
    }
    onclose();
  }

  async function save(event?: SubmitEvent) {
    event?.preventDefault();
    if (!ink) {
      error = 'Choose the ink this swatch shows.';
      return;
    }
    const result: Swatch = {
      ...$state.snapshot(draft),
      paper: draft.paper.trim(),
      nib: draft.nib.trim(),
      notes: draft.notes.trim(),
      sampled_on: draft.sampled_on || null,
    };
    error = '';
    try {
      if (inkUpdate) {
        await collection.run({ type: 'save_ink', ink: { ...$state.snapshot(ink), base_color: inkUpdate } });
        newColor = null;
      }
      await collection.run({ type: 'save_swatch', swatch: result });
      ui.notify(isNew ? `Added a swatch of ${ink.name}.` : `Saved the swatch of ${ink.name}.`);
      onclose(collection.data?.swatches.find((s) => s.id === result.id) ?? result);
    } catch (failure) {
      error = describeError(failure);
    }
  }
</script>

<Sheet icon="palette" open onclose={cancel} title={isNew ? 'New Swatch' : 'Edit'}
  name={isNew ? undefined : savedName}
  wide
>
  <form id="swatch-form" class="editor" onsubmit={save}>
    <aside class="preview">
      {#if adjustIndex >= 0}
        <div class="adjust">
          <CropTool
            src={photoUrl(draft.images[adjustIndex]!.path)}
            bind:image={draft.images[adjustIndex]!}
            ratio={4 / 3}
            label="Tile crop (4:3)"
            ondone={() => (adjusting = undefined)}
          />
        </div>
      {:else}
        <div class="tile-preview">
          <SwatchMedia swatch={draft} {ink} thumb={false} />
          {#if mainImage}
            <Button variant="ghost" size="sm" icon="pencil-simple" onclick={() => (adjusting = mainImage.id)}>Adjust photo</Button>
          {/if}
        </div>
      {/if}
      <div class="photos">
        <p class="kicker">Photos</p>
        <PhotoList
          bind:images={draft.images}
          bind:uploading
          {adjusting}
          onadjust={(id) => (adjusting = id)}
          section="swatches"
          name={ink ? `${ink.brand} ${ink.name}` : 'swatch'}
          ratio={4 / 3}
          {lookup}
        />
      </div>
    </aside>

    <div class="form">
      <fieldset>
        <legend class="kicker">Ink</legend>
        {#if ink}
          <div class="ink">
            <Swab base={ink.base_color} sheen={swabSheen(ink)} size="sm" />
            <div class="grow">
              <p class="strong">{ink.name}</p>
              <p class="meta">{[inkMaker(ink), summary(ink, 2)].filter(Boolean).join(' · ')}</p>
            </div>
            <Button variant="ghost" size="sm" active={picking} onclick={() => (picking = !picking)}>Change</Button>
          </div>
          {#if mainImage && !picking}
            <div class="color">
              {#if inkUpdate}
                <Swab base={inkUpdate} sheen={swabSheen(ink)} size="sm" />
                <p class="hint grow">New color for {ink.name}, set when you save.</p>
                <Button variant="ghost" size="sm" onclick={() => (newColor = null)}>Keep the old one</Button>
              {:else}
                <p class="hint grow">Is this not the color in the photo?</p>
                <Button variant="ghost" size="sm" icon="drop" onclick={takeColor}>Take it from the photo</Button>
              {/if}
            </div>
          {/if}
        {/if}
        {#if picking}
          <SearchPicker
            id="swatch-ink"
            placeholder="Search inks by name, brand or color"
            suggestions={[{ label: 'No swatch yet', items: unswatched.slice(0, 5) }]}
            search={searchInks}
            key={(i: Ink) => i.id}
            selected={draft.ink_id}
            hint="Start typing to search all your inks."
            onpick={(i) => {
              draft.ink_id = i.id;
              picking = false;
            }}
            onclose={() => (picking = false)}
          >
            {#snippet item(i)}
              <Swab base={i.base_color} sheen={swabSheen(i)} size="sm" />
              <span>{i.name}</span>
              <small>{i.brand}</small>
            {/snippet}
          </SearchPicker>
        {/if}
      </fieldset>

      <fieldset>
        <legend class="kicker">Sample</legend>
        <div class="row two">
          <SuggestField label="Paper" bind:value={draft.paper} suggestions={paperSuggestions} />
          <SuggestField label="Nib" bind:value={draft.nib} suggestions={nibSuggestions} />
        </div>
        <div class="date">
          <TextField label="Date" type="date" bind:value={() => draft.sampled_on ?? '', (v) => (draft.sampled_on = v || null)} max={toDateInput(Date.now())} />
        </div>
      </fieldset>

      <fieldset>
        <legend class="kicker">Notes</legend>
        <TextField label="Notes" bind:value={draft.notes} multiline hideLabel placeholder="Paper, pen, conditions…" />
        <div class="scale">
          <span>Show to visitors</span>
          <Switch label="Show notes to visitors" bind:checked={draft.notes_public} />
        </div>
        <p class="hint">{data.settings.showcase.show_notes ? 'Off keeps these notes private.' : 'Notes are hidden from visitors in Settings.'}</p>
      </fieldset>
    </div>
  </form>

  {#snippet footer()}
    <span class:error>
      {#if error}{error}
      {:else if isNew}New swatch
      {:else}Added {formatDate(original.created_at, data.settings.defaults.date_format)}{/if}
    </span>
    <div class="buttons">
      <Button variant="ghost" onclick={cancel}>Cancel</Button>
      <Button type="submit" form="swatch-form" icon="check" disabled={collection.saving || uploading > 0}>
        {isNew ? 'Add swatch' : 'Save swatch'}
      </Button>
    </div>
  {/snippet}
</Sheet>

<style>
  .editor {
    display: grid;
    grid-template-columns: 250px minmax(0, 1fr);
    min-height: 100%;
  }
  .preview {
    display: grid;
    align-content: start;
    justify-items: center;
    gap: 16px;
    padding: 20px 18px;
    border-right: 1px solid var(--line);
    background: var(--bg);
  }
  .photos {
    display: grid;
    gap: 8px;
    width: 100%;
    text-align: left;
  }
  .tile-preview,
  .adjust {
    display: grid;
    justify-items: center;
    gap: 8px;
    width: 100%;
  }
  .form {
    display: grid;
    align-content: start;
    min-width: 0;
    padding: 6px 24px 20px;
  }
  fieldset {
    display: grid;
    gap: 10px;
    min-width: 0;
    margin: 0;
    padding: 14px 0;
    border: 0;
    border-bottom: 1px solid var(--line);
  }
  fieldset:last-child {
    border-bottom: 0;
  }
  legend {
    float: left;
    width: 100%;
    margin-bottom: 2px;
    padding: 0;
  }
  .ink {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-sm);
    background: var(--field);
  }
  .color {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 10px;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .strong {
    font-size: 13px;
    font-weight: 500;
  }
  .meta {
    color: var(--muted);
    font-size: 11.5px;
  }
  .row {
    display: grid;
    gap: 12px;
  }
  .two {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .date {
    width: 180px;
  }
  .scale {
    display: grid;
    grid-template-columns: 124px minmax(0, 1fr);
    align-items: center;
    gap: 10px;
    color: var(--muted);
    font-size: 12.5px;
  }
  .hint {
    color: var(--muted);
    font-size: 11.5px;
  }
  .error {
    color: var(--danger);
  }
  .buttons {
    display: flex;
    gap: 8px;
  }
  @media (max-width: 760px) {
    .editor {
      grid-template-columns: minmax(0, 1fr);
    }
    .preview {
      border-right: 0;
      border-bottom: 1px solid var(--line);
    }
    .form {
      padding: 6px 16px 20px;
    }
    .two {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
