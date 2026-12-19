// New versions: checked after start (can be turned off in Settings) and on
// demand from the menu.

import UpdateDialog from '../components/dialogs/UpdateDialog.svelte';
import { api } from './api';
import { t } from './i18n/index.svelte';
import { settings } from './state/settings.svelte';
import { openDialog, showError, toast } from './state/ui.svelte';

/**
 * `manual`: asked from the menu, so it also says when there is nothing new
 * and reports errors; the automatic check stays quiet and skips the version
 * the user chose to skip.
 */
export async function checkForUpdate(manual: boolean) {
  try {
    const info = await api.checkUpdate();
    if (!info.available) {
      if (manual) toast(t('update.none', { version: info.current }));
      return;
    }
    if (manual) {
      await openDialog(UpdateDialog, { info });
      return;
    }
    if (settings.skipVersion === info.latest) return;
    toast(t('update.available', { version: info.latest }), 'info', 20_000, {
      label: t('update.show'),
      run: () => void openDialog(UpdateDialog, { info }),
    });
  } catch (e) {
    if (manual) showError(e);
  }
}

/** The check after start: a little later, not to slow the start down. */
export function checkAfterStart() {
  if (settings.checkUpdates) setTimeout(() => void checkForUpdate(false), 4000);
}
