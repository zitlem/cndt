// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The planes the mirror dialog offers for a feature (decision 0023). Kept free
// of the page so it can be tested on its own (ui/tests/mirrorplanes.test.mjs).

export type MirrorPlane = "sketch_x" | "sketch_y" | "sketch_z" | "model_x" | "model_y" | "model_z";

/** Only extrudes, holes and revolves can be mirrored. */
export function mirrorPlanes(featureType: string): MirrorPlane[] {
  if (featureType !== "extrude" && featureType !== "hole" && featureType !== "revolve") return [];
  return ["sketch_x", "sketch_y", "sketch_z", "model_x", "model_y", "model_z"];
}
