<!--
  Wiki page editor: title field plus a split Markdown editor with a live,
  debounced preview. Saves use the revision compare-and-swap; a conflict
  (someone else saved first) shows a banner instead of silently overwriting.
-->
<script lang="ts">
  import { renderMarkdown } from '#lib/markdown.ts';
  import { emojifyHtml } from '#lib/emoji.ts';
  import { customEmojis } from '#lib/stores/customEmojis.ts';
  import { selectedServer } from '#lib/stores/servers.ts';
  import { httpBaseFromWs } from '#lib/server-url.ts';
  import { wiki, type WikiPage } from '#lib/stores/wiki.ts';
  import { wikilinks } from '#lib/wiki/links.ts';
  import { dialogs } from '#lib/stores/dialogs.ts';
  import { t } from '#lib/i18n/index.ts';

  
  interface Props {
    channelId: number;
    channelName: string;
    page: WikiPage;
    onSaved: () => void;
    onCancel: () => void;
    /** Bound by the parent to guard page switches while edits are unsaved. */
    dirty?: boolean;
  }

  let {
    channelId,
    channelName,
    page,
    onSaved,
    onCancel,
    dirty = $bindable(false)
  }: Props = $props();

  /** Server-side body cap (mirrors MAX_WIKI_BODY_BYTES). */
  const MAX_BODY_BYTES = 100_000;
  const PREVIEW_DEBOUNCE_MS = 150;

  /* The draft deliberately captures the page as it was when editing started;
     remote updates surface through the conflict banner instead. */
  // svelte-ignore state_referenced_locally
  let title = $state(page.title);
  // svelte-ignore state_referenced_locally
  let body = $state(page.body);
  /** Revision this edit is based on; the save CAS targets it. */
  // svelte-ignore state_referenced_locally
  let baseRevision = $state(page.revision);
  let saving = $state(false);
  /** Set when a save came back conflicted; carries the winning version. */
  let conflict: WikiPage | null = $state(null);

  $effect(() => {
    dirty = title !== page.title || body !== page.body;
  });
  let httpBase = $derived($selectedServer ? httpBaseFromWs($selectedServer) : '');

  // Debounce the preview so typing stays responsive on large pages.
  // svelte-ignore state_referenced_locally
  let previewBody = $state(page.body);
  $effect(() => {
    const next = body;
    const timer = setTimeout(() => {
      previewBody = next;
    }, PREVIEW_DEBOUNCE_MS);
    return () => clearTimeout(timer);
  });
  let previewHtml = $derived(emojifyHtml(renderMarkdown(previewBody), $customEmojis, httpBase));

  let bodyBytes = $derived(new TextEncoder().encode(body).length);
  let tooLarge = $derived(bodyBytes > MAX_BODY_BYTES);

  // Warn before saving when the index shows someone else already saved a
  // newer revision of this page.
  let latestMeta = $derived(($wiki[channelId] ?? []).find((p) => p.slug === page.slug));
  let remoteRevision = $derived(latestMeta?.revision ?? baseRevision);
  let conflictUser = $derived.by(
    () => conflict?.updatedBy ?? (remoteRevision > baseRevision ? latestMeta?.updatedBy : null) ?? null
  );
  let hasConflict = $derived(conflict !== null || remoteRevision > baseRevision);

  async function save() {
    const trimmedTitle = title.trim();
    if (!trimmedTitle) {
      await dialogs.alert({ title: t('wiki.title'), message: t('wikiEditor.needsTitle') });
      return;
    }
    if (tooLarge) {
      await dialogs.alert({ title: t('wiki.title'), message: t('wikiEditor.tooLarge') });
      return;
    }
    saving = true;
    try {
      const result = await wiki.save(channelId, page.slug, trimmedTitle, body, baseRevision);
      if (result.ok) {
        onSaved();
      } else {
        conflict = result.current;
      }
    } catch {
      await dialogs.alert({
        title: t('wiki.title'),
        message: t('wikiEditor.saveFailed')
      });
    } finally {
      saving = false;
    }
  }

  /** Replace the draft with the newest server version. */
  async function loadNewest() {
    try {
      const current = conflict ?? (await wiki.getPage(channelId, page.slug));
      if (current) {
        title = current.title;
        body = current.body;
        baseRevision = current.revision;
      }
      conflict = null;
    } catch {
      await dialogs.alert({
        title: t('wiki.title'),
        message: t('wikiEditor.loadFailed')
      });
    }
  }

  /** Keep the draft; the next save knowingly overwrites the newer version. */
  function keepEditing() {
    baseRevision = conflict?.revision ?? remoteRevision;
    conflict = null;
  }
</script>

<div class="editor">
  <input
    class="field title-field"
    bind:value={title}
    placeholder={t('wikiEditor.pageTitle')}
    maxlength="100"
    aria-label={t('wikiEditor.pageTitle')}
  />

  <div class="panes">
    <textarea
      class="field body-field"
      bind:value={body}
      placeholder={t('wikiEditor.writeMarkdownLinkOther')}
      aria-label={t('wikiEditor.pageContent')}
      spellcheck="false"
    ></textarea>
    <div class="preview wiki-body" {@attach wikilinks({ channelName })} aria-label={t('wikiEditor.preview')}>
      {@html previewHtml}
    </div>
  </div>

  {#if hasConflict}
    <div class="conflict-banner" role="alert">
      <span>
        {#if conflictUser}
          {t('wikiEditor.conflictBy', { name: conflictUser })}
        {:else}
          {t('wikiEditor.conflict')}
        {/if}
      </span>
      <div class="conflict-actions">
        <button class="btn btn-ghost" onclick={loadNewest}>{t('wikiEditor.loadNewestDiscardMy')}</button>
        <button class="btn btn-ghost" onclick={keepEditing}>{t('wikiEditor.keepEditing')}</button>
      </div>
    </div>
  {/if}

  <div class="footer">
    <span class={['byte-counter', { over: tooLarge }]}>
      {t('wikiEditor.bytes', {
        used: bodyBytes.toLocaleString(),
        max: MAX_BODY_BYTES.toLocaleString()
      })}
    </span>
    <div class="footer-actions">
      <button class="btn btn-ghost" onclick={onCancel} disabled={saving}>{t('wikiEditor.cancel')}</button>
      <button class="btn btn-primary" onclick={save} disabled={saving || tooLarge}>
        {t(saving ? 'wikiEditor.saving' : hasConflict ? 'wikiEditor.overwrite' : 'wikiEditor.save')}
      </button>
    </div>
  </div>
</div>

<style>
  .editor {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    flex: 1;
    min-height: 0;
  }

  .title-field {
    font-size: var(--text-lg);
    font-weight: 600;
  }

  .panes {
    display: flex;
    gap: var(--space-3);
    flex: 1;
    min-height: 0;
  }

  .body-field {
    flex: 1;
    min-width: 0;
    resize: none;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    line-height: 1.55;
    padding: var(--space-3);
  }

  .preview {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: var(--space-3);
    border: 1px solid var(--color-surface-outline);
    border-radius: var(--radius-md);
    background: var(--color-surface);
  }

  .conflict-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    flex-wrap: wrap;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
    border: 1px solid color-mix(in srgb, var(--color-warning) 45%, transparent);
    background: color-mix(in srgb, var(--color-warning) 12%, transparent);
    color: var(--color-on-surface);
    font-size: var(--text-sm);
  }

  .conflict-actions {
    display: flex;
    gap: var(--space-2);
  }

  .footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }

  .byte-counter {
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    color: var(--color-muted);
  }

  .byte-counter.over {
    color: var(--color-error);
  }

  .footer-actions {
    display: flex;
    gap: var(--space-2);
  }

  @media (max-width: 900px) {
    .panes {
      flex-direction: column;
    }
  }
</style>
