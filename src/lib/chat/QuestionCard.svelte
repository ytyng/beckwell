<script lang="ts">
  // A question from the agent (AskUserQuestion). Shows the options and a free-text field, and returns the answers with Submit once every question is answered
  import { collectAnswers, emptyDraft, isTextSetAside, restoreSetAsideText, setText, toggleOption } from '$ai-chat/questions.ts';
  import type { QuestionItem } from '$ai-chat/types.ts';
  import ChatActionIcon from './ChatActionIcon.svelte';

  type Props = {
    item: QuestionItem;
    // answers maps question text → answer. null declines without answering
    onAnswer: (answers: Record<string, string> | null) => void;
  };
  let { item, onAnswer }: Props = $props();
  // Answers being chosen (same order as questions). The items are the parent's state, so they are not rewritten here
  let drafts = $state(item.questions.map((question) => emptyDraft(question, item.input)));

  function submit() {
    const answers = collectAnswers(item.questions, drafts);
    if (answers) onAnswer(answers);
  }
</script>

<div class="rounded border px-3 py-2 text-xs {item.decision ? 'border-[#3a3a3a] bg-[#1a1a1a] text-[#888]' : 'border-sky-500 bg-[#0d1a26]'}" data-annotate="question">
  <div class="flex items-start gap-2">
    <span class="shrink-0 font-semibold">Question</span>
    {#if item.title}<span class="min-w-0 text-[#aaa]">{item.title}</span>{/if}
    {#if item.decision}
      <span class="ms-auto shrink-0 {item.decision === 'answered' ? 'text-emerald-400' : item.decision === 'declined' ? 'text-red-400' : 'text-[#888]'}">{item.decision}</span>
    {/if}
  </div>
  {#each item.questions as question, index}
    <div class="mt-2 pt-2 border-t border-[#333]">
      <div class="flex items-start gap-2">
        {#if question.header}<span class="shrink-0 rounded bg-[#333] px-1.5 py-0.5 text-[10px] text-[#ccc]">{question.header}</span>{/if}
        <span class="min-w-0 whitespace-pre-wrap break-words {item.decision ? '' : 'text-[#eee]'}">{question.question}</span>
      </div>
      {#if question.description && !item.decision}<div class="mt-1 text-[#999]">{question.description}</div>{/if}
      {#if item.decision}
        <div class="mt-1 font-mono {item.decision === 'answered' ? 'text-[#9c9]' : 'text-[#777]'}">{item.decision === 'answered' ? item.answers[question.question] : '(no answer)'}</div>
      {:else}
        {#if question.kind === 'choice'}
          <div class="mt-1.5 flex flex-col gap-1">
            {#each question.options as option}
              {@const selected = drafts[index].selected.includes(option.label)}
              <button
                type="button"
                class="flex items-start gap-2 rounded border px-2 py-1 text-left {selected ? 'border-sky-400 bg-[#163049] text-white' : 'border-[#3a3a3a] bg-[#1a1a1a] text-[#ccc] hover:bg-[#262626]'}"
                aria-pressed={selected}
                onclick={() => toggleOption(question, drafts[index], option.label)}
              >
                <span class="shrink-0 font-mono" aria-hidden="true">{question.multiSelect ? (selected ? '☑' : '☐') : selected ? '◉' : '○'}</span>
                <span class="min-w-0">
                  <span class="font-semibold">{option.label}</span>
                  {#if option.description}<span class="ms-2 text-[#999]">{option.description}</span>{/if}
                </span>
              </button>
            {/each}
          </div>
        {/if}
        {@const setAside = isTextSetAside(drafts[index])}
        <div class="mt-1.5 flex items-center gap-1">
          <!-- bind:value turns the value into a number for type="number", so receive it as a string -->
          <!-- Free text set aside by choosing an option is not sent, so show it faded. It comes back only when clicked (merely tabbing past does not change the answer) -->
          <input
            type={question.kind === 'number' ? 'number' : 'text'}
            class="min-w-0 flex-1 bg-[#141414] border border-[#333] rounded px-2 py-1 focus:outline-none focus:border-[#666] {setAside ? 'text-[#666]' : 'text-[#ddd]'}"
            placeholder={question.kind === 'choice' ? 'Other (type your own answer)' : question.placeholder || 'Type your answer'}
            title={setAside ? 'Not sent while an option is selected. Click to use this answer.' : undefined}
            min={question.min ?? undefined}
            max={question.max ?? undefined}
            step={question.step ?? undefined}
            spellcheck="false"
            value={setAside ? drafts[index].aside : drafts[index].text}
            onclick={() => restoreSetAsideText(drafts[index])}
            oninput={(event) => setText(question, drafts[index], event.currentTarget.value)}
            onkeydown={(event) => {
              // WKWebView sends the Enter that confirms a conversion with isComposing: false (keyCode 229)
              if (event.key === 'Enter' && !event.isComposing && event.keyCode !== 229) {
                event.preventDefault();
                submit();
              }
            }}
          />
          {#if question.unit}<span class="shrink-0 text-[#999]">{question.unit}</span>{/if}
        </div>
      {/if}
    </div>
  {/each}
  {#if !item.decision}
    <!-- Place Decline at the left edge and Submit at the right edge, apart, to avoid mis-clicks -->
    <div class="mt-2 flex gap-2 justify-between">
      <button type="button" class="px-3 py-1 rounded bg-[#444] hover:bg-[#555] text-white" title="Decline" aria-label="Decline" onclick={() => onAnswer(null)}><ChatActionIcon name="decline" /></button>
      <button type="button" class="px-3 py-1 rounded bg-sky-700 hover:bg-sky-600 text-white disabled:opacity-40 disabled:hover:bg-sky-700" disabled={collectAnswers(item.questions, drafts) === null} title="Submit" aria-label="Submit" onclick={() => submit()}><ChatActionIcon name="confirm" /></button>
    </div>
  {/if}
</div>
