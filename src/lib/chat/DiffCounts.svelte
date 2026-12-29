<script lang="ts">
  // The number of added and removed lines ("+12 -1")
  import type { FileDiff } from './edit-diff';

  let { files }: { files: FileDiff[] } = $props();
  const added = $derived(files.reduce((sum, file) => sum + file.added, 0));
  const removed = $derived(files.reduce((sum, file) => sum + file.removed, 0));
</script>

<span class="shrink-0 font-mono"><span class="text-emerald-400">+{added}</span> <span class="text-red-400">-{removed}</span></span>
