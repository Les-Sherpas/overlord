import { PluginKitMissingError } from "./errors.ts";
import { type PluginHost, pluginHost } from "./host.ts";
import type { KitWindow } from "./kit.ts";

export {
  buildCiteButton,
  CITED_MS,
  type CiteButtonElement,
  type CiteDocument,
  type CiteElement,
} from "./citeButton.ts";
export type * from "./contract.gen.ts";
// biome-ignore lint/performance/noBarrelFile: the package entry is the SDK's public surface.
export { isBridgeErrorCode, PluginKitMissingError, PluginRequestError } from "./errors.ts";
export type { PluginHost } from "./host.ts";
export {
  type CiteRow,
  CONTRACT,
  type KitInit,
  type KitWindow,
  type OverlordPlugin,
  type PluginFetchAnswer,
  type PluginFetchInit,
  type PluginFetchSecret,
} from "./kit.ts";
export type {
  ChoiceOption,
  IconName,
  ManifestV1,
  Placement,
  ScreenDecl,
  SettingDecl,
} from "./manifest.gen.ts";

/** Resolves once the kit has the host's init frame; rejects with PluginKitMissingError outside Overlord. */
export async function connect(
  win: KitWindow = globalThis as unknown as KitWindow,
): Promise<PluginHost> {
  const kit = win.overlordPlugin;
  if (kit === undefined) {
    throw new PluginKitMissingError();
  }
  return pluginHost(kit, await kit.ready);
}
