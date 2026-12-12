// The TypedMusic extension: the language server (`typed-music lsp`) for checking,
// hovers, completion, formatting and the ▶ lenses, plus playback highlighting and a
// few commands of its own.

import { homedir } from 'node:os';
import { resolve } from 'node:path';
import * as vscode from 'vscode';
import {
  ExecuteCommandRequest,
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  TransportKind,
} from 'vscode-languageclient/node';
import { Playback } from './playback';
import { findServer } from './server';
import { PositionParams, Started, StoppedParams } from './timeline';

/** The checkout the extension was built from (set by esbuild.mjs), or ''. */
declare const BUILD_CHECKOUT: string;

const LANGUAGE = 'typedmusic';
/** Settings the server reads when it starts. */
const SERVER_SETTINGS = [
  'typedMusic.server',
  'typedMusic.language',
  'typedMusic.inlayHints',
  'typedMusic.previewTempo',
];

/** What `activate` returns: for tests. */
export interface Api {
  playback: Playback;
  client(): LanguageClient | undefined;
}

let client: LanguageClient | undefined;

export async function activate(context: vscode.ExtensionContext): Promise<Api> {
  const output = vscode.window.createOutputChannel('TypedMusic');
  const playback = new Playback();
  context.subscriptions.push(output, playback);

  const start = async (): Promise<void> => {
    const config = vscode.workspace.getConfiguration('typedMusic');
    const checkouts = [BUILD_CHECKOUT, resolve(context.extensionPath, '..', '..')];
    const command = findServer(config.get<string>('server.path', ''), checkouts, homedir());
    if (!command) {
      const choice = await vscode.window.showErrorMessage(
        'TypedMusic: the `typed-music` binary was not found. Build it with `cargo build`, or set typedMusic.server.path.',
        'Open Settings',
      );
      if (choice) {
        void vscode.commands.executeCommand('workbench.action.openSettings', 'typedMusic.server.path');
      }
      return;
    }
    output.appendLine(`server: ${command}`);

    const language = config.get<string>('language', 'auto');
    const serverOptions: ServerOptions = { command, args: ['lsp'], transport: TransportKind.stdio };
    const clientOptions: LanguageClientOptions = {
      // the server finds a module's imports next to it, so documents must be files
      documentSelector: [{ language: LANGUAGE, scheme: 'file' }],
      outputChannel: output,
      initializationOptions: {
        language: language === 'auto' ? (vscode.env.language.startsWith('ja') ? 'ja' : 'en') : language,
        inlayHints: {
          types: config.get<boolean>('inlayHints.types', true),
          chordDegrees: config.get<boolean>('inlayHints.chordDegrees', true),
        },
        previewTempo: config.get<number>('previewTempo', 120),
        playbackEvents: true,
      },
    };
    const created = new LanguageClient('typedMusic', 'TypedMusic', serverOptions, clientOptions);
    created.onNotification('typedMusic/playbackStarted', (params: Started) => playback.begin(params));
    created.onNotification('typedMusic/playbackPosition', (params: PositionParams) => playback.moved(params));
    created.onNotification('typedMusic/playbackStopped', (params: StoppedParams) => playback.stopped(params));
    created.onDidChangeState(() => playback.end());
    client = created;
    try {
      await created.start();
    } catch (error) {
      output.appendLine(`the server did not start: ${String(error)}`);
    }
  };

  const restart = async (): Promise<void> => {
    playback.end();
    const old = client;
    client = undefined;
    await old?.stop().catch(() => undefined);
    await start();
  };

  /** Runs a command of the server (`typed-music.run` and the others). */
  const server = async (command: string, args: unknown[]): Promise<void> => {
    if (!client) {
      void vscode.window.showWarningMessage('TypedMusic: the language server is not running.');
      return;
    }
    await client.sendRequest(ExecuteCommandRequest.type, { command, arguments: args });
  };

  const editorDocument = (): vscode.TextDocument | undefined => {
    const document = vscode.window.activeTextEditor?.document;
    if (document?.languageId !== LANGUAGE) {
      void vscode.window.showWarningMessage('TypedMusic: open a .tm file first.');
      return undefined;
    }
    return document;
  };

  context.subscriptions.push(
    vscode.commands.registerCommand('typedMusic.run', async () => {
      const document = editorDocument();
      if (document) {
        await server('typed-music.run', [document.uri.toString()]);
      }
    }),
    vscode.commands.registerCommand('typedMusic.play', async (name?: string) => {
      const document = editorDocument();
      if (!document) {
        return;
      }
      const constant = typeof name === 'string' ? name : await pickConstant(document);
      if (constant) {
        await server('typed-music.play', [document.uri.toString(), constant]);
      }
    }),
    vscode.commands.registerCommand('typedMusic.stop', async () => {
      playback.end();
      await server('typed-music.stop', []);
    }),
    vscode.commands.registerCommand('typedMusic.toggleFollow', async () => {
      const config = vscode.workspace.getConfiguration('typedMusic.playback');
      const follow = !config.get<boolean>('follow', false);
      await config.update('follow', follow, vscode.ConfigurationTarget.Global);
      vscode.window.setStatusBarMessage(`TypedMusic: following the playback ${follow ? 'on' : 'off'}`, 3000);
    }),
    vscode.commands.registerCommand('typedMusic.fetch', async () => {
      const document = editorDocument();
      if (document) {
        await server('typed-music.fetch', [document.uri.toString()]);
      }
    }),
    vscode.commands.registerCommand('typedMusic.restartServer', restart),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (SERVER_SETTINGS.some((section) => event.affectsConfiguration(section))) {
        void restart();
      }
    }),
    vscode.workspace.onWillSaveTextDocument((event) => {
      const document = event.document;
      if (
        document.languageId !== LANGUAGE ||
        !vscode.workspace.getConfiguration('typedMusic', document).get<boolean>('formatOnSave', true) ||
        vscode.workspace.getConfiguration('editor', document).get<boolean>('formatOnSave', false)
      ) {
        return;
      }
      const editor = vscode.window.visibleTextEditors.find((editor) => editor.document === document);
      const options = {
        tabSize: Number(editor?.options.tabSize ?? 4),
        insertSpaces: Boolean(editor?.options.insertSpaces ?? true),
      };
      event.waitUntil(
        Promise.resolve(
          vscode.commands.executeCommand<vscode.TextEdit[] | undefined>(
            'vscode.executeFormatDocumentProvider',
            document.uri,
            options,
          ),
        ).then((edits) => edits ?? []),
      );
    }),
  );

  await start();
  return { playback, client: () => client };
}

export async function deactivate(): Promise<void> {
  await client?.stop();
  client = undefined;
}

/** Asks which constant to play, from the ▶ Play lenses; the one above the cursor first. */
async function pickConstant(document: vscode.TextDocument): Promise<string | undefined> {
  const lenses =
    (await vscode.commands.executeCommand<vscode.CodeLens[]>('vscode.executeCodeLensProvider', document.uri)) ?? [];
  const playable = lenses
    .filter((lens) => lens.command?.command === 'typed-music.play' && typeof lens.command.arguments?.[1] === 'string')
    .map((lens) => ({ name: lens.command!.arguments![1] as string, line: lens.range.start.line }));
  if (playable.length === 0) {
    void vscode.window.showInformationMessage('TypedMusic: this file has no chords or phrase constant to play.');
    return undefined;
  }
  const cursor = vscode.window.activeTextEditor?.selection.active.line ?? 0;
  const above = playable.filter((item) => item.line <= cursor).pop();
  const items = playable.map((item) => ({
    label: item.name,
    description: `line ${item.line + 1}`,
    picked: item === above,
  }));
  if (above) {
    items.unshift(...items.splice(playable.indexOf(above), 1));
  }
  const choice = await vscode.window.showQuickPick(items, { placeHolder: 'Play which constant?' });
  return choice?.label;
}
