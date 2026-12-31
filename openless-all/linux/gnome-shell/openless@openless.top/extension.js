// OpenLess recording capsule for GNOME Shell.
//
// GNOME has no layer-shell, so an app cannot ask for a window that stays on top without
// taking the keyboard. OpenLess draws its capsule in an ordinary Wayland window and names
// it with the marker below; this extension only tells GNOME how to treat that window.
// It reads no text, handles no shortcuts and does not use the network.

import Gio from 'gi://Gio';
import Meta from 'gi://Meta';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

// OpenLess opens the capsule only while this name is owned.
const BUS_NAME = 'top.openless.GnomeOverlay';

// openless-overlay:<connector>:<"center" or gap to the right edge>:<gap to the bottom edge>
const MARKER = /^openless-overlay:([^:]*):(center|\d+):(\d+)$/;

export default class OpenLessExtension extends Extension {
    enable() {
        global.display.connectObject('window-created',
            (_display, window) => this._watch(window), this);
        this._busName = Gio.bus_own_name(Gio.BusType.SESSION, BUS_NAME,
            Gio.BusNameOwnerFlags.NONE, null, null, null);
    }

    disable() {
        Gio.bus_unown_name(this._busName);
        this._busName = 0;
        global.display.disconnectObject(this);
        for (const actor of global.get_window_actors())
            actor.meta_window?.disconnectObject(this);
    }

    // A Wayland window gets its title after it is created and before it is first shown.
    _watch(window) {
        if (window.get_client_type() !== Meta.WindowClientType.WAYLAND)
            return;
        window.connectObject('notify::title', () => {
            const marker = MARKER.exec(window.title ?? '');
            if (!marker)
                return;
            window.disconnectObject(this);
            this._adopt(window, marker);
        }, 'shown', () => window.disconnectObject(this), this);
    }

    _adopt(window, [, connector, right, bottom]) {
        // GNOME never focuses a dock window, neither when it opens nor when it is clicked,
        // and keeps it on every workspace.
        window.set_type(Meta.WindowType.DOCK);
        window.hide_from_window_list();
        const place = () => this._place(window, connector, right, Number(bottom));
        window.connectObject('shown', () => {
            // GNOME can only restack a window once it is shown.
            window.make_above();
            place();
        }, 'size-changed', place, this);
    }

    _place(window, connector, right, bottom) {
        let index = global.backend.get_monitor_manager().get_monitor_for_connector(connector);
        if (index < 0)
            index = Main.layoutManager.primaryIndex;
        const area = Main.layoutManager.getWorkAreaForMonitor(index);
        const {width, height} = window.get_frame_rect();
        const x = right === 'center'
            ? area.x + Math.round((area.width - width) / 2)
            : area.x + area.width - width - Number(right);
        window.move_frame(true, x, area.y + area.height - height - bottom);
    }
}
