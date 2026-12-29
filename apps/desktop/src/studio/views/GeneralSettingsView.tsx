import { RotateCcw, Trash2 } from 'lucide-react';
import { useMemo, useState } from 'react';
import {
  Button,
  PageHeader,
  SegmentedControl,
  Select,
  SettingGroup,
  SettingRow,
  Switch,
} from '../../components/ui/primitives';
import type { StudioStrings } from '../../shared/i18n';
import { clearHistory, resetConfig } from '../../shared/ipc';
import type {
  AppConfig,
  AppConfigPatch,
  UiLanguage,
  UiTheme,
} from '../../shared/types';
import type { StudioToast } from '../StudioApp';

export interface GeneralSettingsViewProps {
  config: AppConfig;
  strings: StudioStrings;
  onUpdateConfig: (patch: AppConfigPatch) => Promise<void>;
  onConfigReplaced: (next: AppConfig) => void;
  onPushToast: (toast: Omit<StudioToast, 'id'>, durationMs?: number) => string;
}

export function GeneralSettingsView({
  config,
  strings,
  onUpdateConfig,
  onConfigReplaced,
  onPushToast,
}: GeneralSettingsViewProps) {
  const [confirmClear, setConfirmClear] = useState(false);
  const [confirmReset, setConfirmReset] = useState(false);
  const [busyAction, setBusyAction] = useState<'clear' | 'reset' | null>(null);

  const themeOptions = useMemo(
    () => [
      { value: 'dark' as UiTheme, label: strings.general.themeDark },
      { value: 'light' as UiTheme, label: strings.general.themeLight },
      { value: 'system' as UiTheme, label: strings.general.themeSystem },
    ],
    [strings.general],
  );

  const languageOptions = useMemo(
    () => [
      { value: 'en' as UiLanguage, label: 'English' },
      { value: 'fa' as UiLanguage, label: 'فارسی' },
    ],
    [],
  );

  const threadOptions = useMemo(
    () => [
      { value: 0, label: strings.general.cpuAuto },
      { value: 1, label: strings.general.cpuLow },
      { value: 2, label: strings.general.cpuBalanced },
      { value: 4, label: strings.general.cpuFast },
    ],
    [strings.general],
  );

  const normalizedThreads = [0, 1, 2, 4].includes(config.stt.threads)
    ? config.stt.threads
    : 0;

  const handleConfirmClearHistory = async () => {
    setBusyAction('clear');
    try {
      const count = await clearHistory();
      setConfirmClear(false);
      onPushToast({
        tone: 'info',
        message: strings.general.historyClearedToast(count),
      });
    } catch (err) {
      onPushToast({
        tone: 'warning',
        message:
          err instanceof Error ? err.message : 'Failed to clear history',
      });
    } finally {
      setBusyAction(null);
    }
  };

  const handleConfirmReset = async () => {
    setBusyAction('reset');
    try {
      const next = await resetConfig();
      onConfigReplaced(next);
      setConfirmReset(false);
      onPushToast({ tone: 'success', message: strings.general.resetToast });
    } catch (err) {
      onPushToast({
        tone: 'warning',
        message:
          err instanceof Error ? err.message : 'Failed to reset settings',
      });
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <div className="flex h-full min-h-0 flex-col overflow-hidden bg-canvas">
      <PageHeader title={strings.general.title} />

      <div className="flex-1 overflow-y-auto px-6 py-6">
        <div className="mx-auto flex max-w-3xl flex-col gap-6">
          {/* Section 1: Interface */}
          <SettingGroup title={strings.general.interfaceSection}>
            <SettingRow
              label={strings.general.appearanceTitle}
              description={strings.general.appearanceDesc}
              control={
                <SegmentedControl
                  value={config.ui.theme}
                  options={themeOptions}
                  onChange={(theme) => void onUpdateConfig({ ui: { theme } })}
                  aria-label={strings.general.appearanceTitle}
                />
              }
            />

            <SettingRow
              label={strings.general.languageTitle}
              description={strings.general.languageDesc}
              control={
                <SegmentedControl
                  value={config.ui.language}
                  options={languageOptions}
                  onChange={(language) =>
                    void onUpdateConfig({ ui: { language } })
                  }
                  aria-label={strings.general.languageTitle}
                />
              }
            />

            <SettingRow
              label={strings.general.startInTrayTitle}
              description={strings.general.startInTrayDesc}
              control={
                <Switch
                  checked={config.ui.startMinimizedToTray}
                  aria-label={strings.general.startInTrayTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({ ui: { startMinimizedToTray: v } })
                  }
                />
              }
            />
          </SettingGroup>

          {/* Section 2: Performance */}
          <SettingGroup title={strings.general.performanceSection}>
            <SettingRow
              label={strings.general.cpuProfileTitle}
              description={strings.general.cpuProfileDesc}
              control={
                <SegmentedControl
                  value={normalizedThreads}
                  options={threadOptions}
                  onChange={(threads) =>
                    void onUpdateConfig({ stt: { threads } })
                  }
                  aria-label={strings.general.cpuProfileTitle}
                />
              }
            />
          </SettingGroup>

          {/* Section 3: Privacy & History */}
          <SettingGroup title={strings.general.privacySection}>
            <SettingRow
              label={strings.general.saveHistoryTitle}
              description={strings.general.saveHistoryDesc}
              control={
                <Switch
                  checked={config.history.saveHistory}
                  aria-label={strings.general.saveHistoryTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({ history: { saveHistory: v } })
                  }
                />
              }
            />

            <SettingRow
              label={strings.general.retentionTitle}
              description={strings.general.retentionDesc}
              control={
                <Select
                  value={String(config.history.retentionDays)}
                  disabled={!config.history.saveHistory}
                  aria-label={strings.general.retentionTitle}
                  containerClassName="w-44"
                  onChange={(e) =>
                    void onUpdateConfig({
                      history: {
                        retentionDays: Number.parseInt(e.target.value, 10),
                      },
                    })
                  }
                >
                  <option value="0">{strings.general.retentionForever}</option>
                  <option value="7">{strings.general.retentionDays(7)}</option>
                  <option value="30">
                    {strings.general.retentionDays(30)}
                  </option>
                  <option value="90">
                    {strings.general.retentionDays(90)}
                  </option>
                </Select>
              }
            />
          </SettingGroup>

          {/* Section 4: Isolated Destructive Actions */}
          <SettingGroup title={strings.general.dangerSection} className="mt-2">
            <SettingRow
              label={strings.general.clearHistoryTitle}
              description={strings.general.clearHistoryDesc}
              control={
                confirmClear ? (
                  <div className="flex items-center gap-2">
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={busyAction !== null}
                      onClick={() => setConfirmClear(false)}
                    >
                      {strings.general.cancel}
                    </Button>
                    <Button
                      variant="destructive"
                      size="sm"
                      disabled={busyAction !== null}
                      onClick={() => void handleConfirmClearHistory()}
                    >
                      <Trash2 className="size-3.5" strokeWidth={1.6} />
                      <span>{strings.general.confirmClear}</span>
                    </Button>
                  </div>
                ) : (
                  <Button
                    variant="destructive"
                    size="sm"
                    onClick={() => {
                      setConfirmReset(false);
                      setConfirmClear(true);
                    }}
                  >
                    <Trash2 className="size-3.5" strokeWidth={1.6} />
                    <span>{strings.general.clearHistoryBtn}</span>
                  </Button>
                )
              }
            />

            <SettingRow
              label={strings.general.resetTitle}
              description={strings.general.resetDesc}
              control={
                confirmReset ? (
                  <div className="flex items-center gap-2">
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={busyAction !== null}
                      onClick={() => setConfirmReset(false)}
                    >
                      {strings.general.cancel}
                    </Button>
                    <Button
                      variant="destructive"
                      size="sm"
                      disabled={busyAction !== null}
                      onClick={() => void handleConfirmReset()}
                    >
                      <RotateCcw className="size-3.5" strokeWidth={1.6} />
                      <span>{strings.general.confirmReset}</span>
                    </Button>
                  </div>
                ) : (
                  <Button
                    variant="destructive"
                    size="sm"
                    onClick={() => {
                      setConfirmClear(false);
                      setConfirmReset(true);
                    }}
                  >
                    <RotateCcw className="size-3.5" strokeWidth={1.6} />
                    <span>{strings.general.resetBtn}</span>
                  </Button>
                )
              }
            />
          </SettingGroup>
        </div>
      </div>
    </div>
  );
}
