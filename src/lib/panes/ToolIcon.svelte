<script lang="ts" module>
  // Material Design Icons included in the bundled RobotoMono Nerd Font Mono
  const glyphs = {
    files: '\u{F0256}', // folder_outline
    folder: '\u{F024B}',
    file: '\u{F09EE}', // file_document_outline
    preview: '\u{F0DCB}', // file_eye_outline
    terminal: '\u{F018D}', // console
    subagents: '\u{F167A}', // robot_outline
    background: '\u{F08D6}', // cogs
    edit: '\u{F0CB6}', // pencil_outline
    view: '\u{F06D0}', // eye_outline
    save: '\u{F0818}', // content_save_outline
    refresh: '\u{F0450}',
  };
  export type ToolIconName = keyof typeof glyphs;
</script>

<script lang="ts">
  let { name }: { name: ToolIconName } = $props();
</script>

<span class="inline-flex size-4 shrink-0 items-center justify-center align-middle text-xl leading-none" data-glyph={glyphs[name]} aria-hidden="true"></span>

<style>
  span::before {
    content: attr(data-glyph);
    font-family: 'RobotoMono Nerd Font Mono';
    font-weight: normal;
  }
</style>
