<script lang="ts">
  /** A small centered dialog for quick actions such as Ink a pen. */
  import type { Snippet } from 'svelte';
  import { askOnEscape, lockScroll } from '../modal';
  import Button from './Button.svelte';

  let {
    open,
    onclose,
    title,
    footer,
    children,
    fullscreenOnPhone = false,
  }: {
    open: boolean;
    onclose: () => void;
    title: string;
    footer?: Snippet;
    children: Snippet;
    /** Fill the screen on phones (e.g. Ink a pen); small confirmations stay small. */
    fullscreenOnPhone?: boolean;
  } = $props();

  let dialog: HTMLDialogElement | undefined = $state();

  $effect(() => {
    if (!dialog) return;
    if (open && !dialog.open) dialog.showModal();
    if (!open && dialog.open) dialog.close();
  });

  $effect(() => {
    if (open) return lockScroll();
  });
</script>

<dialog
  bind:this={dialog}
  class="dialog"
  class:fullscreen={fullscreenOnPhone}
  aria-label={title}
  onkeydown={(event) => askOnEscape(event, onclose)}
  oncancel={(event) => {
    // The back gesture on Android, or Esc without focus in here. (A file picker's cancel bubbles up too.)
    if (event.target !== dialog) return;
    event.preventDefault();
    onclose();
  }}
  onclose={() => {
    // Closed by the browser whatever we said: show it again, then ask.
    if (!open) return;
    dialog?.showModal();
    onclose();
  }}
  onclick={(event) => {
    if (event.target === dialog) onclose();
  }}
>
  {#if open}
    <header>
      <h3>{title}</h3>
      <Button variant="ghost" icon="x" aria-label="Close" onclick={onclose} />
    </header>
    <div class="body">{@render children()}</div>
    {#if footer}<footer>{@render footer()}</footer>{/if}
  {/if}
</dialog>

<style>
  .dialog {
    margin: 64px auto auto;
    padding: 0;
    width: min(580px, calc(100vw - 32px));
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-lg);
    background: var(--surface);
    color: var(--fg);
    box-shadow: 0 24px 60px rgba(0, 0, 0, 0.35);
  }
  @media (max-width: 600px) {
    .dialog.fullscreen[open] {
      display: grid;
      grid-template-rows: auto 1fr auto;
      width: 100vw;
      max-width: 100vw;
      height: 100dvh;
      max-height: none;
      margin: 0;
      border: 0;
      border-radius: 0;
    }
    .dialog.fullscreen .body {
      align-content: start;
      overflow-y: auto;
    }
    .dialog.fullscreen footer {
      flex-wrap: wrap;
      padding-bottom: calc(12px + env(safe-area-inset-bottom));
    }
  }
  .dialog::backdrop {
    background: var(--scrim);
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 12px 16px 12px 20px;
    border-bottom: 1px solid var(--line);
  }
  .body {
    padding: 18px 20px;
    display: grid;
    gap: 12px;
  }
  footer {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    padding: 12px 20px;
    border-top: 1px solid var(--line);
    font-size: 12px;
    color: var(--muted);
  }
</style>
