import { window } from '@kit.ArkUI';

/**
 * Launch handoff before the page exists. The ability owns the main window;
 * pages must not select the last window, which may be a sheet or dialog.
 * Layout always follows the real window.
 */
export class Boot {
  static mainWindow?: window.Window;
  static pendingRoute: string = '';
}
