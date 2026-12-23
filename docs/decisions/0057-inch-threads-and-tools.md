# 0057: Unified threads and an inch tool library

## Decision

- Tapped holes and tap tools take Unified coarse and fine sizes, #4-40 to
  3/4-10 (ASME B1.1 sizes), beside the metric coarse ones.
- A Unified tap drill is the standard number, letter or fraction drill, not
  major minus pitch, because the planner matches a drill by its exact size.
- The first setup of an inch project loads an inch library (`inch_tools`) in
  the same slots as the metric one. An existing library is left as it is.

## Consequences

- Cutting data are the metric library's, unproven. Check them before cutting.
- A file that uses a Unified thread needs this version to open.
