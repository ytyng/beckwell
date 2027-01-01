<script lang="ts">
  import { onMount } from 'svelte';
  import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
  import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
  import { highlightSelectionMatches, searchKeymap } from '@codemirror/search';
  import { EditorState } from '@codemirror/state';
  import { oneDark } from '@codemirror/theme-one-dark';
  import { drawSelection, EditorView, highlightActiveLine, keymap, lineNumbers } from '@codemirror/view';

  // text is only read when the editor is made. Lines are separated by \n in both directions
  let { text, onChange, onSave }: { text: string; onChange: (text: string) => void; onSave: () => void } = $props();

  let host: HTMLDivElement;

  onMount(() => {
    const view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: text,
        extensions: [
          lineNumbers(),
          history(),
          drawSelection(),
          highlightActiveLine(),
          highlightSelectionMatches(),
          EditorState.allowMultipleSelections.of(true),
          EditorView.lineWrapping,
          markdown({ base: markdownLanguage }),
          oneDark,
          EditorView.theme({ '&': { height: '100%', fontSize: '13px' }, '.cm-scroller': { fontFamily: "'RobotoMono Nerd Font Mono', monospace" } }),
          keymap.of([{ key: 'Mod-s', run: () => (onSave(), true) }, indentWithTab, ...searchKeymap, ...defaultKeymap, ...historyKeymap]),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) onChange(update.state.doc.toString());
          }),
        ],
      }),
    });
    view.focus();
    return () => view.destroy();
  });
</script>

<div bind:this={host} class="flex-1 min-h-0 overflow-hidden" data-annotate="markdown-editor"></div>
