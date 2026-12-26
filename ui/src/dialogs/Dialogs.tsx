import { SettingsDialog } from "../settings/SettingsDialog";
import { type OpenDialog, closeDialog, useView } from "../state/view";
import { AddSourceDialog } from "./AddSource";
import { ClipDialog } from "./Clip";
import { DiagnosticsDialog } from "./Diagnostics";
import { AboutDialog, CloseDialog, ConfirmDialog, NameDialog, ShortcutsDialog } from "./Messages";
import { RecordingsDialog } from "./Recordings";
import { WelcomeDialog } from "./Welcome";

function One({ dialog }: { dialog: OpenDialog }) {
  const close = () => closeDialog(dialog.key);
  switch (dialog.type) {
    case "settings":
      return <SettingsDialog page={dialog.page} onClose={close} />;
    case "add_source":
      return <AddSourceDialog onClose={close} />;
    case "recordings":
      return <RecordingsDialog onClose={close} />;
    case "clip":
      return <ClipDialog recording={dialog.recording} onClose={close} />;
    case "diagnostics":
      return <DiagnosticsDialog tab={dialog.tab} onClose={close} />;
    case "shortcuts":
      return <ShortcutsDialog onClose={close} />;
    case "about":
      return <AboutDialog onClose={close} />;
    case "welcome":
      return <WelcomeDialog onClose={close} />;
    case "close":
      return <CloseDialog onClose={close} />;
    case "confirm":
      return (
        <ConfirmDialog
          options={dialog.options}
          onAnswer={(yes) => {
            close();
            dialog.answer(yes);
          }}
        />
      );
    case "name":
      return (
        <NameDialog
          title={dialog.title}
          action={dialog.action}
          value={dialog.value}
          submit={dialog.submit}
          onClose={close}
        />
      );
  }
}

/** The open windows. Only the one on top can be used. */
export function Dialogs() {
  const dialogs = useView((v) => v.dialogs);
  return dialogs.map((dialog, index) => (
    <div key={dialog.key} inert={index < dialogs.length - 1}>
      <One dialog={dialog} />
    </div>
  ));
}
