import { ImeHoldSurface } from './ImeHoldSurface'
import { HoldOptions } from './ImeVoicePanel'
import { inputSession as session } from '../../inputmethod/InputSession'

// Space owns release; the shared overlay owns visible controls, never the local session.
@Component
export struct ImeComputerVoice {
  @Prop phase: string = ''
  @LocalStorageProp('computerChoiceEpoch') choiceEpoch: number = -1
  @Prop surfaceHeight: number = 224
  @Prop holdLift: number = 0
  @LocalStorageProp('computerVoiceHolding') holding: boolean = false
  @LocalStorageProp('computerVoiceSystem') system: boolean = false
  @LocalStorageProp('computerVoiceCaptureEnded') captureEnded: boolean = false
  @LocalStorageProp('computerVoiceSlide') slide: string = ''
  @LocalStorageProp('computerVoicePicker') picker: string = ''
  @LocalStorageProp('computerVoiceStyleName') styleName: string = ''
  @LocalStorageProp('computerVoiceLangName') langName: string = ''
  @LocalStorageProp('computerVoiceCancelArmed') cancelArmed: boolean = false
  @LocalStorageProp('computerVoiceWave') samples: number[] = [0, 0, 0]
  @LocalStorageProp('imeReducedMotion') reducedMotion: boolean = false

  // Computer dictation publishes three peaks, not the local eleven. Interpolate
  // each half of the same 21-bar meter without reading the local recording state.
  private amplitude(index: number): number {
    const offset = Math.abs(index - 10) / 5
    const left = Math.min(1, Math.floor(offset))
    return this.samples[left] + (this.samples[left + 1] - this.samples[left]) * (offset - left)
  }

  private peaks(): number[] {
    const values: number[] = []
    for (let i = 0; i <= 10; i++) values.push(this.amplitude(10 + i))
    return values
  }

  build() {
    ImeHoldSurface({
      phase: this.phase, holding: this.holding, audioReady: this.phase === 'recording',
      armed: this.cancelArmed, slide: this.slide, captureEnded: this.captureEnded, picker: this.picker,
      styleName: this.styleName, langName: this.langName,
      samples: this.peaks(), reducedMotion: this.reducedMotion, shortSurface: this.surfaceHeight < 224, holdHeight: this.surfaceHeight,
      onTileArea: (index: number, area: Area) => session.setComputerTile(index, Number(area.globalPosition.x),
        Number(area.globalPosition.y) - this.holdLift, Number(area.width), Number(area.height)),
      onTile: (index: number, action: string) => {
        if (index === 0) session.cancelComputerVoice(this.choiceEpoch)
        else session.changeComputerPicker(this.choiceEpoch, this.picker === action ? '' : action)
      },
      onFinish: () => { if (this.phase === 'recording' && !this.holding) session.computerVoice(this.choiceEpoch) },
      onCancel: () => session.cancelComputerVoice(this.choiceEpoch)
    }) {
      if (this.picker === 'translate') {
        HoldOptions({ computer: true, lift: this.holdLift, intent: 'translate', system: this.system })
      } else {
        HoldOptions({ computer: true, lift: this.holdLift, intent: 'polish', system: this.system })
      }
    }
  }
}
