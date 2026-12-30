// The system's file dialogs. Tests put their own answers here: a headless run has no dialogs.
import { FileDialog } from "nsh/desktop";

export const files: {
  open(options: { title: string }): Promise<string | null>;
  save(options: { title: string; fileName: string }): Promise<string | null>;
} = {
  open: (options) => FileDialog.openFile(options),
  save: (options) => FileDialog.saveFile(options),
};

export const fileName = (path: string) => path.split(/[\\/]/).at(-1) ?? path;
