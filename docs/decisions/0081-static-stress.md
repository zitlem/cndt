# 0081: Linear static stress analysis

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

A designer wants a rough answer to "will it bend or break?".

## Decision

- The part is filled with identical brick elements (8 nodes, with Wilson's incompatible modes so bending is right), solved by preconditioned conjugate gradients without assembling the matrix. No new dependency.
- Faces are held fully, or carry a total force spread over them by area. Reports largest von Mises stress, largest movement and the factor against yield.
- Checked against an axial bar (PL/AE) and a cantilever (PL³/3EI plus shear, Mc/I).
- Nothing is saved in the file; the case is given each time.

## Options considered

- **Voxel bricks (chosen).** Meshes any solid without a mesher.
- **Tetrahedra.** Follow curves but need a mesh generator, and linear ones are stiff in bending.

## Consequences

Curved surfaces are stepped, so their stresses are rough. Peaks at held edges and sharp corners depend on element size. No gravity, pressure, contact, thermal or modal analysis, and no colour plot. Not for safety-critical decisions.
