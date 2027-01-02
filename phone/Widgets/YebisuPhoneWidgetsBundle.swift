import SwiftUI
import WidgetKit

/// Everything the widget extension draws.
@main
struct YebisuPhoneWidgetsBundle: WidgetBundle {
    var body: some Widget {
        FleetActivity()
        WaitingWidget()
    }
}
