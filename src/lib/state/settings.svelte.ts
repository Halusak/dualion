import type { Lang } from '../i18n/index.svelte';
import type { SizeFormat } from '../format';
import type { Location, Rule, SortKey, ViewMode } from '../types';

export interface HotlistItem {
  name: string;
  location: Location;
}

export interface Settings {
  lang: 'auto' | Lang;
  theme: 'system' | 'light' | 'dark';
  density: 'compact' | 'normal' | 'comfortable';
  fontSize: number;
  /** Size of the whole interface in percent (web view zoom). */
  uiScale: number;
  /** Look for a new version after start. */
  checkUpdates: boolean;
  /** A version the user chose not to be told about again. */
  skipVersion: string;
  toolbarLabels: boolean;
  toolbarColors: boolean;
  toolbarLarge: boolean;
  /** Weight of the interface font: 400 regular, 350 semilight, 300 light. */
  fontWeight: number;
  /** Every other row of the file lists a shade different. */
  stripedRows: boolean;
  /** Drive letter before the folder name in tab names (C: Users). */
  tabDriveLetter: boolean;
  /** Double-click on a tab closes it (otherwise renames it). */
  tabDblClickClose: boolean;
  showHidden: boolean;
  showUp: boolean;
  /** Show the tab bar even with a single tab. */
  alwaysShowTabs: boolean;
  /** Drive buttons above each panel. */
  driveBar: boolean;
  /** How many lines a file name may take in the lists (1 = never wrap). */
  nameLines: number;
  /** Show related files (icon.png + icon.psd …) as one group. */
  groupFiles: boolean;
  /** Metadata columns (dimensions, duration, artist …) in the details view. */
  metaColumns: boolean;
  /** Columns chosen by hand for a folder (path -> column ids); others use the automatic preset. */
  folderColumns: Record<string, string[]>;
  /** File index for instant search. `roots` empty = home folder, `excludes` null = defaults. */
  index: { enabled: boolean; roots: string[]; excludes: string | null; hidden: boolean; meta: boolean; skipCloud: boolean };
  /** Semantic (AI) search through a local Ollama. `roots` empty = Documents, Desktop, Downloads. */
  semantic: { enabled: boolean; endpoint: string; model: string; roots: string[]; images: boolean; visionModel: string; assistantModel: string };
  /** Folder rules (automatic sorting). */
  rules: { enabled: boolean; list: Rule[] };
  /** Column widths of the search results (px). */
  searchWidths: Record<string, number>;
  /** Widths of metadata columns (id -> px). */
  metaWidths: Record<string, number>;
  functionBar: boolean;
  toolbar: boolean;
  /** Keep the favorites shortcuts visible in the toolbar. */
  favoritesBarOpen: boolean;
  restoreSession: boolean;
  confirmDelete: boolean;
  useTrash: boolean;
  confirmCopy: boolean;
  /** Show a progress window for copying / moving (it can be sent to the background). */
  progressDialog: boolean;
  verify: boolean;
  editor: string;
  terminal: string;
  /** Folder of the saved servers file (sites.vault); empty = app data folder. */
  sitesDir: string;
  sizeFormat: SizeFormat;
  /** 'auto' (by language) or a pattern such as `DD.MM.YYYY HH:mm`. */
  dateFormat: string;
  typeAhead: 'jump' | 'filter';
  thumbSize: number;
  defaultView: ViewMode;
  defaultSort: SortKey;
  /** Column widths in px; `name` 0 = fill the remaining space. */
  colWidths: ColWidths;
  /** Same columns, right panel (used when `syncColumns` is off). */
  rightColWidths: ColWidths;
  rightMetaWidths: Record<string, number>;
  /** Both panels share column widths. */
  syncColumns: boolean;
  /** Clear marks of the tab you leave. */
  unmarkOnTabSwitch: boolean;
  /** Clear marks after dragging the files somewhere. */
  unmarkAfterDrop: boolean;
  /** Select files with the right mouse button. */
  rightClickSelect: boolean;
  /** Clear marks after opening several marked files at once. */
  unmarkAfterOpen: boolean;
  showAttrs: boolean;
  /** Attributes as a number (octal permissions, hex Windows attributes). */
  attrsNumeric: boolean;
  hotlist: HotlistItem[];
  split: number;
  /** User overrides of keyboard shortcuts: command id -> combos. */
  keymap: Record<string, string[]>;
}

export type ColWidths = { name: number; folder: number; ext: number; size: number; date: number; attrs: number };

export const defaultSettings = (): Settings => ({
  lang: 'auto',
  theme: 'system',
  density: 'normal',
  fontSize: 0,
  uiScale: 100,
  checkUpdates: true,
  skipVersion: '',
  toolbarLabels: false,
  toolbarColors: false,
  toolbarLarge: false,
  fontWeight: 350,
  stripedRows: true,
  tabDriveLetter: true,
  tabDblClickClose: true,
  showHidden: false,
  showUp: true,
  alwaysShowTabs: true,
  driveBar: true,
  metaColumns: true,
  groupFiles: true,
  nameLines: 1,
  folderColumns: {},
  metaWidths: {},
  searchWidths: {},
  rules: { enabled: true, list: [] },
  semantic: { enabled: false, endpoint: 'http://localhost:11434', model: 'embeddinggemma', roots: [], images: false, visionModel: 'gemma3:4b', assistantModel: 'gemma3:4b' },
  index: { enabled: true, roots: [], excludes: null, hidden: false, meta: true, skipCloud: false },
  functionBar: true,
  toolbar: true,
  favoritesBarOpen: false,
  restoreSession: true,
  confirmDelete: true,
  useTrash: true,
  confirmCopy: true,
  progressDialog: true,
  verify: false,
  editor: '',
  terminal: '',
  sitesDir: '',
  sizeFormat: 'auto',
  dateFormat: 'auto',
  typeAhead: 'jump',
  thumbSize: 128,
  defaultView: 'details',
  defaultSort: 'name',
  colWidths: { name: 0, folder: 220, ext: 64, size: 92, date: 136, attrs: 84 },
  rightColWidths: { name: 0, folder: 220, ext: 64, size: 92, date: 136, attrs: 84 },
  rightMetaWidths: {},
  syncColumns: false,
  unmarkOnTabSwitch: false,
  unmarkAfterDrop: false,
  rightClickSelect: true,
  unmarkAfterOpen: true,
  showAttrs: false,
  attrsNumeric: false,
  hotlist: [],
  split: 0.5,
  keymap: {},
});

export const settings: Settings = $state(defaultSettings());

export function applySettings(saved: Partial<Settings> | null) {
  if (!saved) return;
  const d = defaultSettings();
  for (const k of Object.keys(d) as (keyof Settings)[]) {
    if (saved[k] !== undefined && typeof saved[k] === typeof d[k]) {
      (settings as unknown as Record<string, unknown>)[k] = saved[k];
    }
  }
  settings.colWidths = { ...d.colWidths, ...(saved.colWidths ?? {}) };
  // The right panel starts from the shared widths of older versions.
  settings.rightColWidths = { ...settings.colWidths, ...(saved.rightColWidths ?? {}) };
  if (!saved.rightMetaWidths) settings.rightMetaWidths = { ...settings.metaWidths };
  settings.rules = { ...d.rules, ...(saved.rules && typeof saved.rules === 'object' ? saved.rules : {}) };
  if (!Array.isArray(settings.rules.list)) settings.rules.list = [];
  settings.semantic = { ...d.semantic, ...(saved.semantic && typeof saved.semantic === 'object' ? saved.semantic : {}) };
  settings.index = { ...d.index, ...(saved.index && typeof saved.index === 'object' ? saved.index : {}) };
  if (saved.keymap && typeof saved.keymap === 'object' && !Array.isArray(saved.keymap)) {
    const km: Record<string, string[]> = {};
    for (const [k, v] of Object.entries(saved.keymap)) if (Array.isArray(v)) km[k] = v.filter((x) => typeof x === 'string');
    settings.keymap = km;
  }
}
