import { getCurrentWebview } from '@tauri-apps/api/webview';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { api } from './api';
import { i18n, langFromLocale } from './i18n/index.svelte';
import { platform } from './platform';
import { app } from './state/app.svelte';
import { settings } from './state/settings.svelte';
import { applyAccent } from './theme';

/**
 * Theme, accent colour, density, font size and language of a window, kept
 * in sync with the settings. Call while a root component initialises.
 */
export function useAppearance() {
  const root = document.documentElement;
  root.dataset.platform = platform;

  const mq = window.matchMedia('(prefers-color-scheme: dark)');
  let systemDark = $state(mq.matches);
  mq.addEventListener('change', (e) => (systemDark = e.matches));
  if (platform === 'linux') {
    // WebKitGTK does not follow KDE (nor always GNOME): ask the desktop, again
    // whenever the window comes back to the front (the theme may have changed).
    const ask = () =>
      void api
        .systemDark()
        .then((d) => {
          if (d !== null) systemDark = d;
        })
        .catch(() => {});
    ask();
    window.addEventListener('focus', ask);
  }
  const dark = $derived(settings.theme === 'dark' || (settings.theme === 'system' && systemDark));

  $effect(() => {
    root.dataset.theme = dark ? 'dark' : 'light';
    applyAccent(app.info.accent, dark);
  });
  $effect(() => {
    void getCurrentWindow()
      // Linux: the window frame follows what the desktop told us.
      .setTheme(settings.theme !== 'system' ? settings.theme : platform === 'linux' ? (dark ? 'dark' : 'light') : null)
      .catch(() => {});
  });
  $effect(() => {
    const zoom = Math.min(250, Math.max(50, settings.uiScale || 100)) / 100;
    void getCurrentWebview()
      .setZoom(zoom)
      .catch(() => {});
  });
  $effect(() => {
    root.dataset.density = settings.density;
    root.style.setProperty('--fs', settings.fontSize > 0 ? `${settings.fontSize}px` : '');
    root.style.setProperty('--fw', String(settings.fontWeight || 400));
  });
  $effect(() => {
    i18n.lang = settings.lang === 'auto' ? langFromLocale(app.info.locale) : settings.lang;
    root.lang = i18n.lang;
  });
}
