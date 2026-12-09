// Checking for updates from anywhere: the app at start and every few hours
// (App.tsx), the application menu's and the user menu's Check for Updates….
// What it finds shows as a toast.

import { checkForUpdates } from "../platform/updater";
import { isDemo } from "./engine";
import { announce } from "./feedback";

/** Whether this is a release that updates itself: the demo (tests, the web,
 * phones) is not. */
export const canUpdate = !isDemo;

/** Checks for updates. `asked`: the user chose Check for Updates…, so "up
 * to date" (or a failed check) shows too. */
export function checkNow(asked = false): void {
  void checkForUpdates({ notify: (message, action) => announce(message, action), asked });
}
