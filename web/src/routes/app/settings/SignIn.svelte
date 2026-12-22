<script lang="ts">
  /** Settings → Signing in: the owner's passkeys. */
  import type { Snippet } from 'svelte';
  import { addPasskey, listPasskeys, removePasskey, type PasskeyInfo } from '../../../lib/api';
  import Button from '../../../lib/components/Button.svelte';
  import Icon from '../../../lib/components/Icon.svelte';
  import { formatDate } from '../../../lib/format';
  import { ui } from '../../../lib/stores/ui.svelte';
  import type { DateFormat } from '../../../lib/types/DateFormat';

  let {
    row,
    dateFormat,
  }: {
    /** Settings' own layout for a label, help text and control. */
    row: Snippet<[string, string, Snippet]>;
    dateFormat: DateFormat;
  } = $props();

  let passkeys = $state<PasskeyInfo[] | null>(null);
  let adding = $state(false);

  $effect(() => {
    listPasskeys().then((list) => (passkeys = list), ui.fail.bind(ui));
  });

  async function add() {
    adding = true;
    try {
      passkeys = [...(passkeys ?? []), await addPasskey()];
      ui.notify('Passkey added.');
    } catch (error) {
      ui.fail(error);
    } finally {
      adding = false;
    }
  }

  async function remove(passkey: PasskeyInfo) {
    const last = passkeys?.length === 1;
    const ok = await ui.confirm({
      title: 'Remove this passkey?',
      message: `The passkey “${passkey.name}” for ${passkey.site} will stop working, and other devices signed in with it are signed out.${
        last ? ' It is your last one: to sign in again you will need a setup code from the server.' : ''
      }`,
      confirm: 'Remove passkey',
      danger: true,
    });
    if (!ok) return;
    try {
      passkeys = await removePasskey(passkey.id);
      ui.notify('Passkey removed.');
    } catch (error) {
      ui.fail(error);
    }
  }
</script>

{#snippet addButton()}
  <Button size="sm" icon="key" disabled={adding} onclick={add}>{adding ? 'Adding…' : 'Add a passkey'}</Button>
{/snippet}
{@render row(
  'Passkeys',
  `The only way to sign in: your fingerprint, face or screen lock. A passkey works only at the address it was added at; this one is ${location.hostname}.`,
  addButton,
)}
{#if passkeys?.length}
  <ul>
    {#each passkeys as passkey (passkey.id)}
      <li>
        <Icon name="key" size={16} />
        <div>
          <p class="name">{passkey.name} <span>· {passkey.site}</span></p>
          <p class="when">
            Added {formatDate(passkey.created_at, dateFormat)} ·
            {passkey.last_used_at ? `last used ${formatDate(passkey.last_used_at, dateFormat)}` : 'not used yet'}
          </p>
        </div>
        <Button variant="ghost" size="sm" icon="trash" aria-label="Remove the passkey {passkey.name}" onclick={() => remove(passkey)} />
      </li>
    {/each}
  </ul>
{/if}

<style>
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: 12px;
    padding-block: 10px;
    border-bottom: 1px solid var(--line);
  }
  li > :global(svg) {
    flex: none;
    color: var(--muted);
  }
  li div {
    flex: 1;
    min-width: 0;
  }
  .name {
    font-size: 13.5px;
    overflow-wrap: anywhere;
  }
  .name span,
  .when {
    color: var(--muted);
  }
  .when {
    font-size: 12.5px;
  }
</style>
