<script lang="ts">
  // Material Design Icons included in the bundled RobotoMono Nerd Font Mono
  const glyphs = {
    send: '\u{F1165}', // send_outline
    queue: '\u{F0120}', // tray_arrow_down
    stop: '\u{F04DB}',
    stopping: '\u{F051F}', // timer_sand
    move: '\u{F129D}', // truck_outline
    reconnect: '\u{F0450}', // refresh
    end: '\u{F03C4}', // octagon_outline
    resume: '\u{F040A}', // play
    confirm: '\u{F012C}', // check
    decline: '\u{F073A}', // cancel
  };

  let { name }: { name: keyof typeof glyphs } = $props();
</script>

<!-- Keep the icon characters out of conversation search and copying -->
<span class="inline-flex size-4 items-center justify-center align-middle text-2xl leading-none" data-glyph={glyphs[name]} aria-hidden="true"></span>

<style>
  span::before {
    content: attr(data-glyph);
    font-family: 'RobotoMono Nerd Font Mono';
    font-weight: normal;
  }
</style>
