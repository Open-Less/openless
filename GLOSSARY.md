# OpenLess

OpenLess turns speech into text for the selected destination. OpenLess 将语音转为文字，交给用户选择的目标。

## Language

**Dictation · 听写**

One recording and the work needed to produce its text. A new dictation can start while an earlier one finishes.

一段录音及生成文字的过程。上一段仍在处理时，可以开始下一段。

**Transcript · 识别原文**

The text recognized from the recording before polishing or translation.

录音识别出的文字，尚未润色或翻译。

**Provider · 供应商**

The service or local engine that performs a task such as speech recognition.

提供语音识别等能力的服务或本地引擎。

**AI channel · AI 渠道**

A saved configuration for one **provider**. Two channels can use the same provider with different accounts or models.

一套已保存的**供应商**配置。同一供应商可以有多个渠道，分别使用不同的账号或模型。

**History · 历史记录**

Saved sessions that a user can reopen to review text and any retained recordings.

用户可以重新打开的会话，包含可查看的文字和仍在保留期内的录音。

**Activity · 听写活动**

Counts, characters and duration by date or application. Activity has its own retention rules.

按日期或应用汇总的听写次数、字数与时长。活动统计有独立的保留规则。

**Usage ledger · 用量账本**

Service calls and their reported consumption. Clearing the ledger leaves **history** intact.

服务调用及其上报的消耗。清空账本会保留**历史记录**。

**Recording limit · 录音保留上限**

The number of recorded sessions to keep. Several audio files for the same session count once.

最多保留录音的会话数。同一会话有多个音频文件也只计一次。
