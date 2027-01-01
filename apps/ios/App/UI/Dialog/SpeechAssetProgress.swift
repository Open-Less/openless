import OpenLessShared

extension DialogAPI {
  func presentSpeechAsset(_ engine: LocalSpeechEngineKind, _ activity: SpeechAssetActivity) {
    let local = engine == .senseVoice
    let id = local ? "sensevoice-download" : "apple-speech-asset"
    switch activity {
    case let .progress(detail, fraction, cancel):
      upsertProgress(
        id: id,
        icon: local ? .waveform : .cpu,
        title: local ? "正在下载离线语音模型" : "正在准备系统语音资源",
        detail: detail,
        fraction: fraction,
        delayMs: local ? (cancel == nil ? 0 : 350) : 400,
        onCancel: cancel
      )
    case let .completed(detail):
      completeProgress(id: id, title: local ? "离线语音模型已就绪" : "系统语音资源已就绪", detail: detail)
    case let .failed(reason):
      failProgress(id: id, title: local ? "离线语音模型下载失败" : "系统语音准备失败", reason: reason)
    case .dismissed:
      dismissProgress(id: id)
    }
  }
}
