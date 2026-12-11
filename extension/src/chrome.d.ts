// The few extension APIs this extension uses (Chrome and Edge, Manifest V3).
// Written by hand to keep the build free of extra packages.

declare namespace chrome {
  namespace storage {
    const local: {
      get(keys: string[]): Promise<Record<string, unknown>>;
      set(items: Record<string, unknown>): Promise<void>;
    };
  }
  namespace runtime {
    const id: string;
    const onInstalled: { addListener(cb: () => void): void };
    function getURL(path: string): string;
    function openOptionsPage(): Promise<void>;
    interface MessageSender {
      id?: string;
    }
    function sendMessage(message: unknown): Promise<any>;
    const onMessage: {
      addListener(cb: (message: unknown, sender: MessageSender, sendResponse: (r: unknown) => void) => boolean | void): void;
    };
  }
  namespace contextMenus {
    interface OnClickData {
      menuItemId: string | number;
      selectionText?: string;
    }
    function create(p: { id: string; title: string; contexts: string[] }): void;
    function removeAll(): Promise<void>;
    const onClicked: { addListener(cb: (info: OnClickData) => void): void };
  }
  namespace tabs {
    interface Tab {
      id?: number;
      url?: string;
    }
    function create(p: { url: string }): Promise<unknown>;
    function query(q: { active: boolean; currentWindow: boolean }): Promise<Tab[]>;
  }
  namespace omnibox {
    const onInputEntered: { addListener(cb: (text: string) => void): void };
    function setDefaultSuggestion(s: { description: string }): void;
  }
  namespace scripting {
    interface RegisteredContentScript {
      id: string;
      js: string[];
      matches: string[];
      runAt?: "document_start" | "document_end" | "document_idle";
      persistAcrossSessions?: boolean;
    }
    function executeScript(o: { target: { tabId: number }; files: string[] }): Promise<unknown>;
    function registerContentScripts(s: RegisteredContentScript[]): Promise<void>;
    function unregisterContentScripts(f: { ids: string[] }): Promise<void>;
    function getRegisteredContentScripts(f?: { ids: string[] }): Promise<RegisteredContentScript[]>;
  }
  namespace permissions {
    function request(p: { origins: string[] }): Promise<boolean>;
    function remove(p: { origins: string[] }): Promise<boolean>;
  }
}
