<script lang="ts">
  /**
   * Signing in, only ever with a passkey. A browser without one for this
   * address adds it here with a setup code from the server.
   */
  import { addPasskey, getSession, signInWithPasskey } from '../../lib/api';
  import Button from '../../lib/components/Button.svelte';
  import TextField from '../../lib/components/TextField.svelte';
  import { passkeysPossible } from '../../lib/passkeys';
  import { describeError } from '../../lib/stores/ui.svelte';

  let {
    onsignedin,
    showcase = false,
  }: {
    onsignedin: () => void;
    /** The showcase is on, so visitors can go back to it. */
    showcase?: boolean;
  } = $props();

  let step = $state<'checking' | 'impossible' | 'sign-in' | 'set-up'>(passkeysPossible() ? 'checking' : 'impossible');
  let added = $state(false);
  let code = $state('');
  let error = $state('');
  let busy = $state(false);

  $effect(() => {
    if (step !== 'checking') return;
    getSession().then(
      (session) => (step = session.has_passkey ? 'sign-in' : 'set-up'),
      (failure) => {
        error = describeError(failure);
        step = 'sign-in';
      },
    );
  });

  /** Runs one step, showing what went wrong under it. */
  async function attempt(work: () => Promise<void>) {
    busy = true;
    error = '';
    try {
      await work();
    } catch (failure) {
      error = describeError(failure);
    } finally {
      busy = false;
    }
  }

  const signIn = () =>
    attempt(async () => {
      await signInWithPasskey();
      onsignedin();
    });

  function setUp(event: SubmitEvent) {
    event.preventDefault();
    void attempt(async () => {
      await addPasskey(code);
      added = true;
      step = 'sign-in';
    });
  }

  function show(next: 'sign-in' | 'set-up') {
    error = '';
    step = next;
  }
</script>

<main>
  <div class="card">
    <div class="brand">
      <img src="/icons/nib-128.png" alt="" height="40" />
      <h1>Inkubator</h1>
    </div>
    {#if step === 'impossible'}
      <p class="lead">You can’t sign in at this address.</p>
      <p class="muted note">
        Inkubator is opened with a passkey, and browsers allow those only at an https:// address with a name, or on
        localhost. Open Inkubator at such an address.
      </p>
    {:else if step === 'sign-in'}
      {#if added}
        <p class="muted note" role="status">Passkey added. Now sign in with it.</p>
      {:else if !showcase}
        <p class="muted note">This collection is private. Sign in to see it.</p>
      {/if}
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      <Button icon="key" disabled={busy} onclick={signIn}>
        {busy ? 'Waiting for your device…' : 'Sign in with a passkey'}
      </Button>
      {#if !added}
        <button type="button" class="link" onclick={() => show('set-up')}>Add a passkey with a setup code</button>
      {/if}
    {:else if step === 'set-up'}
      <p class="lead">Add a passkey for this address</p>
      <form onsubmit={setUp}>
        <TextField
          label="Setup code"
          bind:value={code}
          placeholder="XXXX-XXXX-XXXX"
          autocomplete="off"
          autocapitalize="characters"
          spellcheck="false"
          required
        />
        <p class="muted note">
          The code comes from the server: it is in the log when Inkubator starts without a passkey, or run
          <code>inkubator setup-code</code> there.
        </p>
        {#if error}<p class="error" role="alert">{error}</p>{/if}
        <Button type="submit" icon="key" disabled={busy}>{busy ? 'Waiting for your device…' : 'Add a passkey'}</Button>
      </form>
      <button type="button" class="link" onclick={() => show('sign-in')}>I have a passkey</button>
    {/if}
    {#if showcase}<a class="link" href="/">Back to the collection</a>{/if}
  </div>
</main>

<style>
  main {
    min-height: 100dvh;
    display: grid;
    place-items: center;
    padding: 16px;
  }
  .card,
  form {
    display: grid;
    gap: 14px;
  }
  .card {
    width: min(340px, 100%);
    padding: 28px;
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    background: var(--surface);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 6px;
  }
  .note {
    font-size: 13px;
  }
  .card :global(.btn) {
    justify-content: center;
  }
  .lead {
    font-weight: 500;
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--muted);
    font-size: 13px;
    text-align: center;
    text-decoration: underline;
    cursor: pointer;
  }
  .error {
    color: var(--danger);
    font-size: 13px;
  }
</style>
