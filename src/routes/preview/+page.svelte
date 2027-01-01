<script lang="ts">
  // A window that shows one file of the explorer (src-tauri/src/preview_window.rs). The file is in the query
  import { onMount } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import FilePreview from '$lib/projects/FilePreview.svelte';

  const query = new URLSearchParams(window.location.search);
  const target = query.get('target') ?? 'local';
  const path = query.get('path') ?? '';
  // The folder path is relative to. Not in the query: the projects folder
  const base = query.get('folder');
  let preview: FilePreview;

  onMount(() => {
    const appWindow = getCurrentWindow();
    const listening = appWindow.onCloseRequested((event) => {
      if (!preview.isDirty()) return;
      event.preventDefault();
      preview.leave(() => void appWindow.destroy());
    });
    return () => void listening.then((stop) => stop());
  });
</script>

<!-- The agent may have changed the file while another window was in front -->
<svelte:window onfocus={() => preview.refresh()} />

<div class="flex h-screen w-screen flex-col"><FilePreview bind:this={preview} {target} {base} {path} /></div>
