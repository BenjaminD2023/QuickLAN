import type { Bootstrap } from "./types";

export const internetHost: Bootstrap = {
  endpoint: "iroh://host",
  operator: "n0 public network",
};

export function usesInternet(nodes: Bootstrap[]) {
  return nodes.some((node) => node.endpoint.startsWith("iroh://"));
}
