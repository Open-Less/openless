const STYLE_LLM_MISSING = 'style_llm_missing';

type Translate = (key: string, options?: Record<string, string>) => string;

/** Maps the message codes hosts send to the capsule onto localized text. */
export function capsuleMessageText(message: string | undefined, t: Translate): string | undefined {
  if (
    message === 'empty_transcript' ||
    message === '未识别到语音，录音已保留，可在历史中重新转录'
  ) {
    return t('capsule.emptyTranscript');
  }
  if (message === STYLE_LLM_MISSING) {
    return t('capsule.styleNeedsLlm');
  }
  return message;
}
