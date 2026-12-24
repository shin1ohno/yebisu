import ActivityKit
import BellKit
import SwiftUI
import WidgetKit

/// What the widget extension draws. Part NOTICES adds the widgets for the Home
/// Screen and the Lock Screen here.
@main
struct YebisuPhoneWidgetsBundle: WidgetBundle {
    var body: some Widget {
        FleetActivity()
    }
}

/// The Live Activity with the whole fleet. A placeholder; part NOTICES draws it.
///
/// `FleetView.of(_:keys:isStale:hubNowMs:ended:)` decides what is shown and what
/// can be pressed; `SealKeys.all()` works on a locked phone too. A button is
/// `Button(intent: AnswerIntent(choice, for: card))`.
struct FleetActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: FleetAttributes.self) { context in
            Text("\(context.state.waiting)").padding()
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.center) { Text("\(context.state.waiting)") }
            } compactLeading: {
                Image(systemName: "bell")
            } compactTrailing: {
                Text("\(context.state.waiting)")
            } minimal: {
                Text("\(context.state.waiting)")
            }
        }
    }
}
