import SwiftUI
import WidgetKit

@main
struct OpenLessRecordingWidgetBundle: WidgetBundle {
  var body: some Widget {
    OpenLessRecordingControl()
    OpenLessRecordingLiveActivity()
  }
}
