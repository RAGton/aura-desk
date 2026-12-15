import i18n from "./i18n";

/**
 * Error messages raised by the browser fallback.
 *
 * The backend answers in the user's language through its own locale files;
 * the browser fallback has no backend, so it resolves the same wording
 * here from the frontend locale files. Keys live under `errors.*`.
 */
export const ERROR_KEYS = {
  taskTitleEmpty: "errors.taskTitleEmpty",
  taskTitleInvalid: "errors.taskTitleInvalid",
  projectNameRequired: "errors.projectNameRequired",
  pomodoroNotRunning: "errors.pomodoroNotRunning",
  pomodoroNoneActive: "errors.pomodoroNoneActive",
  focusCompletedBody: "errors.focusCompletedBody",
  reminderTitleRequired: "errors.reminderTitleRequired",
  exceptionNoteRequired: "errors.exceptionNoteRequired",
  unavailableInBrowser: "errors.unavailableInBrowser",
  githubUnavailableInBrowser: "errors.githubUnavailableInBrowser",
  updaterUnavailableInBrowser: "errors.updaterUnavailableInBrowser",
  pluginActionUnavailableInBrowser: "errors.pluginActionUnavailableInBrowser",
  hindsightMaintenanceUnavailableInBrowser: "errors.hindsightMaintenanceUnavailableInBrowser",
} as const;

/** Resolve an error key to the message in the active locale. */
export function errorMessage(key: string): string {
  return i18n.t(key);
}

/**
 * Resolves any thrown value to a message the user can read.
 *
 * When the value carries an i18n key — the browser fallback raises its
 * degradations that way — the key is translated. Anything else is returned
 * untouched, so a backend message is never mangled.
 */
export function localizeError(err: unknown): string {
  const raw = err instanceof Error ? err.message : String(err);
  const key = raw.replace(/^Error:\s*/, "");
  if (key && i18n.exists(key)) {
    return i18n.t(key);
  }
  return raw;
}
