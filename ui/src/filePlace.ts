import { api, joinRemote, parentRemote, type LocalFolder, type PathStat } from "./api";
import { isWindowsPath, localJoin, localName, localNamer } from "./localNames";
import { t } from "./i18n";
import { isServerRoot, serverParent, serverPath } from "./smbPath";

/** Another open SSH tab whose files can be shown beside those of this one. */
export interface Server {
  tabKey: string;
  title: string;
  /** Null while the tab is not connected. */
  sessionId: string | null;
}

/** Where files are: this computer or a server. */
export interface Place {
  /** Changes with the session, so that nothing of an old connection stays. */
  id: string;
  /** Null for this computer. */
  server: { tabKey: string; title: string; sessionId: string } | null;
  /** The folder to begin with. */
  start(): Promise<string>;
  list(path: string): Promise<LocalFolder>;
  /** Links are followed. */
  stat(path: string): Promise<PathStat>;
  /** True when the folder was created now. */
  ensureDir(path: string): Promise<boolean>;
  join(dir: string, name: string): string;
  /** Names here for the entries of another place, for one transfer into `dir`. */
  namer(dir: string): (dir: string, name: string) => string;
  ignoresCase(dir: string): boolean;
  /** Whether nothing can be created in this folder. */
  fixed?(dir: string): boolean;
}

export const COMPUTER: Place = {
  id: "local",
  server: null,
  start: api.localStart,
  list: api.localList,
  stat: api.localStat,
  ensureDir: api.localEnsureDir,
  join: localJoin,
  namer: (dir) => localNamer(isWindowsPath(dir)),
  ignoresCase: isWindowsPath,
};

export function serverPlace(tabKey: string, title: string, sessionId: string): Place {
  return {
    id: sessionId,
    server: { tabKey, title, sessionId },
    start: () => api.sftpOpen(sessionId),
    list: async (path) => {
      const real = await api.sftpRealpath(sessionId, path);
      return { path: real, parent: real === "/" ? null : parentRemote(real), entries: await api.sftpList(sessionId, real) };
    },
    stat: (path) => api.sftpStat(sessionId, path),
    ensureDir: (path) => api.sftpEnsureDir(sessionId, path),
    join: joinRemote,
    // A server may send any name, `../x` too.
    namer: () => (_dir, name) => localName(name, false),
    ignoresCase: () => false,
  };
}

/** The shares of a server that `smbFilesOpen` has signed in to; `root` is `\\\\server`. */
export function smbPlace(root: string): Place {
  return {
    id: root,
    server: null,
    start: async () => root,
    list: async (path) => {
      const real = serverPath(root, path);
      if (real === null) throw new Error(t("smbcopy.bad_path", { root }));
      return { ...(await api.smbFilesList(real)), path: real, parent: serverParent(root, real) };
    },
    stat: api.localStat,
    ensureDir: api.localEnsureDir,
    join: localJoin,
    namer: () => localNamer(true),
    ignoresCase: () => true,
    fixed: (dir) => isServerRoot(root, dir),
  };
}
