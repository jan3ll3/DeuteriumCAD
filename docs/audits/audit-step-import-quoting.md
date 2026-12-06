# Audit: STEP import for 3D-print quoting

Scope: can the kernel read customer STEP files well enough to price a 3D
print, next to or instead of the production converter? Measured on a real corpus
of 26 customer files and on synthetic failure probes, with a profile of
where import time goes and a performance fix (commit "STEP import: pcurve
fitting 10 to 250 times faster on B-spline parts, same bodies"). The
customer files are not in the repository and are described here only by
exporter (a letter per exporting system), schema, size and face counts.

## Verdict

| Question | Answer |
|---|---|
| Accurate enough to quote? | Yes on this corpus: volume within 0.13 % and area within 0.17 % of the production converter on all 24 loadable files |
| Fast enough? | Yes on this corpus: the three slow B-spline parts went from 261 / 167 / 70 s to 1.1 / 6.9 / 6.5 s in the first pass and 0.7 / 0.6 / 1.8 s in the second. Every part file imports in under 2 s on 16 threads and under 5.3 s on one thread (as in a browser worker); the production converter takes up to 66 s |
| Lighter than the production converter? | Yes: peak heap 1 to 280 MB against 164 to 1511 MB process memory for the production converter |
| Safe to gate a quote today? | **No.** It fails silently on B-spline poles and seams and on loose vertex tolerances (0 or 47 % wrong volume with no error), 3 of 24 meshes have small cracks, a skipped face still leaves a shell flagged closed, and the 159 MB assembly now finishes with a meaningless total volume and no error |
| Recommendation | Run it in shadow mode next to the production converter (decision test below) after fixing silent failures (fix list items 1 to 3) |

## Use case

Quoting reads a customer upload and needs, per part:

- volume (material cost) and surface area (finishing cost);
- bounding box (build volume, orientation, machine fit);
- a watertight triangle mesh (support estimate, slicing, preview).

What matters is, in order: no silently wrong numbers, a result for every
real file, then speed and memory (the import may run in a browser worker:
wasm32, one thread, 4 GB ceiling). B-rep features, PMI and assembly
structure only matter as far as they change the solids.

## Fixes made

All four changes leave every corpus body identical (same volume, area,
triangle count, bounding box, open edges and warnings to the printed
digits), and `cargo test --workspace` passes (2353 tests).

| Change | Where | Effect |
|---|---|---|
| Skip the global search when the local Newton step lands on the surface (within 1e-6): the old rule picked the local point in that case anyway | `Surface::closest_point_near` | 31 to 67 % of projections need no global search |
| Evaluate the global search's seed grid once per fitted pcurve, not per point | `SeedGrid`, `NurbsSurface::seed_grid`, `closest_point_in` | the global search drops from about 2 ms to tens of microseconds on large surfaces |
| Fit the pcurves of all faces of a shell in parallel, then add the faces in file order | `Body::coedge_pcurve`, `Body::loop_pcurves`, STEP `face_plan` / `face_commit` | 2.5 to 4 times faster on 16 threads; same body for 1 or N threads (tested) |
| Solve the B-spline interpolation in band storage instead of a dense n x n matrix | `linalg::BandMatrix`, `Nurbs::interpolate_with_params` | up to 128 MB per call before, multiplied by the thread count once fitting ran in parallel (817 MB peak on a 4.6 MB file); now linear |

Before and after on the three slow files (parse plus B-rep build plus
tessellation, release build, Ryzen 9 6900HS; "before" ran 4 files at a
time with the profiling timers in, "after" one file at a time):

| File | Faces / NURBS | Before | After, 16 threads | After, 1 thread | Production converter | Peak heap before / after |
|---|---|---|---|---|---|---|
| P01, STEP toolkit AP214, 1.3 MB | 38 / 38 | 260.7 s | 1.06 s | 2.97 s | 0.98 s | 41 / 41 MB |
| P02, exporter B AP242, 3.5 MB | 489 / 294 | 167.3 s | 6.91 s | 34.2 s | 2.95 s | 192 / 83 MB |
| P03, exporter A AP203, 36.7 MB | 12063 / 4911 | 69.6 s | 6.45 s | 20.4 s | 66.4 s | 402 / 402 MB |
| All 24 loadable files | | 518 s | 16.5 s | 62 s | 92 s | |

The 159 MB assembly from exporter E (X2 below), which did not finish in 30
minutes before, imported in 325 s (337 s with tessellation) at 2.2 GB
peak heap after this pass and in 22 s at 1.4 GB after the second, but the
result is not usable: see X2 under "Corpus results".

## Second pass: projection, parser, tessellation

A stage profile of X2 after the first pass (timers around each stage of
the reader, not committed) put 217 of its 249 s in pcurve fitting, at 2989
CPU-seconds over 44 480 faces: a long tail of faces of 0.5 to 26 s each,
either with hundreds of B-spline edges (16 ms per edge) or with a few edges
whose pcurves came out with 4000 to 8000 poles. Counting the Newton
iterations of `NurbsSurface::closest_point_seeded` on six of those faces
showed why: 98 % of the searches ran the full 60 iterations.

| Finding | Cause | Change | Where |
|---|---|---|---|
| 98 % of projections ran 60 iterations | the search converged in a few steps, then wandered in rounding noise: with coordinates near 5000 mm the steps stayed at 1e-13 to 1e-12, never under the absolute 1e-14 stop | stop once the step on the surface is under 1e-13 of the coordinates' size (and small in parameters, so steps across a collapsed row go on) | `closest_point_seeded` |
| Runaway pcurves (thousands of poles) | off a strongly curved patch the Hessian of the squared distance is indefinite and Newton cycled (period 3) or went to the farthest point; the fit interpolated those noisy samples and refined to the 4096-point cap | Gauss-Newton step where the Hessian is not positive definite, halve any step that goes uphill | `closest_point_seeded` |
| Searches creeping along a domain edge | when the foot of the point lies past an edge, the step solved for both parameters, the clamped one did not move and the other crept 1e-8 per iteration | the free parameter takes its own one-dimensional step | `closest_point_seeded` |
| Edge reading 1 s (P03), 8 s (X2) | the reader integrated every edge's arc length to test it against 2e-6 mm | measure the length only when the chord is that short (the length is at least the chord: same answer) | STEP `edge` |
| Validation 0.8 s (P03), 6 s (X2) | the same arc-length integration in the zero-length-edge check | the same chord test; faces and edges checked in parallel, issues in the same order | `validate` |
| Assembly scans 7 s (X2) | `rep_items` and `nauo_transform` scanned every entity per representation and occurrence | product structure indexed once | `index_structure` |
| Parse 2.4 s and 1.3 GB (X2) | every name, list and number allocated; a `Param` was 56 bytes | interned names, 24-byte `Param`, exact-size slices, numbers parsed in place, entities in file order with an id table and a list per type (`of_type` no longer scans) | `p21` |

After the projection change, four corpus files differed from the first
pass. Comparing them face by face against an integrated reference area
found a tessellator bug, not a geometry change: on P04 one face lost 23.4
of its 420.9 mm2. Its loop closes 2e-6 mm off its start in 3D (so the
closing duplicate was kept) but at its start in parameter space to 2e-15;
the zero-length constraint between the two points let the inside/outside
fill mark two corner triangles outside, and whether it did depended on the
rounding of the points. Boundary points within 1e-9 of the face's size in
parameter space are now one vertex, as spade already made of equal ones
(`tessellate_face`; test `a_loop_closing_a_rounding_error_from_its_start_tessellates_whole`).
The same fix gives back about 10 mm2 of missing triangles on P02.

Second-pass results against the first pass (parse plus build, release,
same machine, one file at a time):

| File | 16 threads | 1 thread | Peak heap |
|---|---|---|---|
| P01 | 1.00 to 0.68 s | 2.78 to 1.83 s | 41 to 35 MB |
| P02 | 6.84 to 0.56 s | 33.8 to 2.67 s | 67 to 52 MB |
| P03 | 6.24 to 1.81 s | 19.1 to 5.25 s | 402 to 280 MB |
| All 24 part files | 15.9 to 3.6 s | 59.3 to 11.2 s | |
| X2 (159 MB assembly) | 325 to 22.5 s (337 to 27.5 s with tessellation) | | 2203 to 1443 MB |

20 of the 24 part files give the same output to the printed digits. P04
and P05 differ in the third decimal of the volume, and P08 has 26 fewer
triangles with the same volume and area. P02 has 226 open edges instead
of 286, and its volume moved from -0.113 % to +0.155 % of the production converter's: the
tessellation fix restored missing triangles, and the volume of a cracked
mesh depends on where its cracks are. One and 16 threads give identical
output. `cargo test --workspace` passes (2359 tests).

After this pass the global closest-point search behind tracking never
beat the local result on the part files (0 of about 1.3 million searches
on P01 to P05) but still ran for every sample of an edge lying more than
1e-6 off its surface. A third pass runs it while tracking the 65 points
of a fit and, for the samples of the interpolation, only when a sample
lands farther off the surface than the tracked points around it
(`Surface::closest_point_from`); the seed grid is built once per face
(`Body::face_pcurves`). The 24 part files give identical output; on one
thread they take 7.6 s in all (P01 / P02 / P03: 0.53 / 1.57 / 4.29 s), on
16 threads 2.6 s. X2 takes 16.7 s; its totals move by about a millionth
(area +0.03 mm2, 325 more of 10.8 million triangles), where the search
had found points marginally closer than the tracked branch.

X2's remaining time is a handful of thin strip faces (one is 0.05 mm
wide) whose edges lie up to 0.01 mm off the surface: their projections
jump between the strip's boundary and its interior, and a fit to 1e-5 mm
refines to the 4096-point cap (up to 5 s for one edge). Fitting to the
file's declared tolerance (fix list item 3) is the fix for those.

## Corpus results

26 customer files. X1 is not a STEP file (a binary STL with a `.stp`
extension); both readers refuse it cleanly. X2 is a 159 MB exporter E
(2024) AP242 assembly (39 solids, 4 shell models, 44 482 faces, 12 951 of
them B-spline) that neither reader finished in 5 minutes before this
audit. With the fix the kernel finishes it in 337 s (one process, 16
threads) and reports success, but 4 of its 43 bodies are open shell models
whose signed volumes (-6 to -32 million mm3) swamp the total, 5 bodies have
negative volume, at least 200 loops have uv gaps and validation lists
52 299 topology issues; watertightness was not measured (10.8 million
triangles). The production converter finishes it in 408 s with 0 triangles, also flagged
success. The other 24 files each give one closed solid. "Open" counts mesh edges used once after a
max(1e-6 x diagonal, 1e-4 mm) weld (0 = watertight); "warn" is the
reader's warning count (capped at 200), with the "loop is not closed in
parameter space" ones in brackets. dV and dA are the kernel's (default
tessellation) against the production converter at setting A (0.1 mm absolute
deflection). Values are after the second pass (only P02 changed in the printed digits).

| id | Exporter, schema | MB | Faces / NURBS | Volume mm3 (production converter) | dV % | dA % | Open | Warn |
|---|---|---|---|---|---|---|---|---|
| P01 | STEP toolkit (CAD unknown), AP214 | 1.3 | 38 / 38 | 884.4 | -0.013 | +0.163 | 0 | 1 (0) |
| P02 | exporter B, AP242 | 3.5 | 489 / 294 | 212 628 | +0.155 | +0.030 | **226** | 201 (200) |
| P03 | exporter A (2023), AP203 | 36.7 | 12063 / 4911 | 10 558 | +0.045 | -0.004 | 0 | 1 (0) |
| P04 | exporter B, AP242 | 0.4 | 138 / 25 | 51 462 | +0.026 | +0.013 | **9** | 18 (17) |
| P05 | exporter C (2023), AP214 | 0.6 | 254 / 74 | 52 504 | +0.105 | +0.048 | **18** | 10 (9) |
| P06 | exporter A (2023), AP214 | 0.6 | 160 / 26 | 134 021 | -0.066 | +0.006 | 0 | 1 (0) |
| P07 | exporter C (2021), AP214 | 0.4 | 231 / 22 | 62 271 | +0.058 | -0.017 | 0 | 0 |
| P08 | exporter A (2023), AP214 | 1.7 | 756 / 4 | 443 555 | -0.074 | +0.019 | 0 | 0 |
| P09 | exporter A (2023), AP214 | 4.6 | 2038 / 0 | 1 709 978 | -0.063 | +0.006 | 0 | 0 |
| P10 | exporter A (2023), AP214 | 1.5 | 699 / 0 | 440 743 | -0.097 | +0.016 | 0 | 0 |
| P11 | exporter A (2023), AP214 | 1.5 | 664 / 0 | 465 375 | -0.092 | +0.016 | 0 | 1 (0) |
| P12 | exporter A (2023), AP214 | 0.3 | 132 / 0 | 143 794 | -0.029 | +0.000 | 0 | 0 |
| P13 | exporter A (2023), AP214 | 1.1 | 484 / 0 | 332 060 | -0.085 | +0.019 | 0 | 0 |
| P14 | exporter A (2023), AP214 | 0.4 | 166 / 0 | 218 791 | -0.011 | -0.005 | 0 | 0 |
| P15 | exporter A (2023), AP214 (mirror of P16) | 0.6 | 256 / 0 | 130 268 | -0.132 | +0.014 | 0 | 1 (0) |
| P16 | exporter A (2023), AP214 (mirror of P15) | 0.6 | 256 / 0 | 130 266 | -0.130 | +0.013 | 0 | 1 (0) |
| P17 | exporter A (2023), AP214 | 0.1 | 34 / 0 | 63 959 | +0.004 | +0.011 | 0 | 0 |
| P18 | exporter A (2023), AP214 | 0.2 | 58 / 0 | 48 430 | +0.043 | +0.051 | 0 | 1 (0) |
| P19 | exporter A (2023), AP214 | 0.5 | 197 / 0 | 1 025 214 | -0.007 | -0.008 | 0 | 1 (0) |
| P20 | exporter A (2023), AP214 | 0.7 | 268 / 0 | 1 012 341 | -0.007 | -0.008 | 0 | 1 (0) |
| P21 | exporter A (2023), AP214 | 0.4 | 152 / 0 | 852 403 | -0.006 | -0.007 | 0 | 1 (0) |
| P22 | exporter A (2023), AP214 | 0.8 | 149 / 0 | 75 912 | +0.011 | -0.016 | 0 | 0 |
| P23 | exporter D, AP203 (mirror of P24) | 0.05 | 32 / 0 | 9 385 | -0.003 | +0.004 | 0 | 1 (0) |
| P24 | exporter D, AP203 (mirror of P23) | 0.05 | 32 / 0 | 9 385 | -0.002 | +0.004 | 0 | 1 (0) |

The single warning on most exporter A and D parts is "N topology
issue(s) after import" (fitted pcurves deviating from their edge by more
than the 1e-4 mm validation tolerance); it does not affect the mesh.

## Comparison with the production converter

| Axis | Kernel (after the fix) | Production converter (setting A) | Better |
|---|---|---|---|
| Volume | within 0.16 % of the production converter on 24/24 (median 0.04 %); mirror pairs agree within 2e-6 | reference | tie on this corpus |
| Area | within 0.17 % (P01 +0.16 %: the converter's coarse 0.1 mm mesh; setting B moves it 0.06 % toward the kernel) | reference | tie |
| Watertight mesh | 21/24; 3 cracked (9, 18, 226 open edges), all exporter B / C files with B-spline faces | 24/24 (a few zero-area slivers) | production converter |
| Time, analytic parts | 0.01 to 0.3 s | 0.25 to 5.1 s (about 0.2 s is Node and wasm start-up) | kernel |
| Time, B-spline parts | 0.03 to 1.8 s (16 threads), up to 5.3 s on 1 thread | 0.7 to 66 s | kernel, except P01 on one thread |
| Memory | 1 to 280 MB peak heap (counting allocator) | 164 to 1511 MB process RSS, 29 to 1396 MB wasm heap | kernel |
| Mass properties | from the tessellation (about 0.1 % at default settings) | exact B-rep integration | production converter |
| 159 MB assembly | 27.5 s, 1.4 GB heap, success with a meaningless total volume (open shells, negative-volume bodies) | 408 s, 0 triangles, flagged success (2 GB wasm cap) | neither |

The kernel's numbers here are the native build. In a browser worker it
runs on one thread (the "1 thread" column); wasm was not measured.

## Profiling findings

No sampling profiler was available without installing software, so the
worktree was instrumented temporarily (atomic timers and counters around
each stage; not committed). Release build, 4 files at a time.

Where the time went before the fix (seconds, one thread):

| Stage | P01 (38 NURBS faces) | P02 (294) | P03 (4911) |
|---|---|---|---|
| Parse | 0.01 | 0.05 | 0.45 |
| Topology build except pcurves (edges, surfaces, loop repair) | 0.03 | 0.20 | 1.8 |
| **Pcurve fitting** | **260.4** | **166.8** | **65.4** |
| of which: global closest-point search on B-spline surfaces | 259.5 | 149.6 | 57.4 |
| of which: local Newton projection | 0.4 | 15.8 | 5.7 |
| of which: interpolation solve (dense) | 0.3 | 0.8 | 0.5 |
| Inside-out check (coarse tessellation) | 0.10 | 0.05 | 0.16 |
| Validation | 0.02 | 0.12 | 1.36 |
| Tessellation (default) | 0.09 | 0.05 | 0.14 |
| Mass properties | 0.002 | 0.004 | 0.012 |
| **Total** | **260.6** | **167.3** | **69.4** |

Pcurve fitting counts:

| | P01 | P02 | P03 |
|---|---|---|---|
| Coedges / fitted (not exact) pcurves | 184 / 184 | 2386 / 1755 | 62780 / 25628 |
| Projections onto B-spline surfaces | 173 425 | 529 105 | 1 990 994 |
| ... of which already on the surface (within 1e-6 mm) | 31 % | 37 % | 67 % |
| Projections during interpolation, all surface types | 161 281 | 591 717 | 2 798 682 |
| Knots produced: total, largest pcurve | 32 620, 1 304 | 120 440, 3 180 | 705 036, 304 |
| Interpolation rounds per pcurve | 1.5 | 1.7 | 1.4 |

What this says:

- Every projection fell back to the global search: `closest_point_near`
  always ran `NurbsSurface::closest_point`, which evaluates a
  (3 nu + 1) x (3 nv + 1) grid of the surface (38 000 points for a 70 x 61
  net, about 2 ms) before its own Newton step, then kept the local point
  anyway when that was on the surface.
- The fit tolerance (1e-5 mm) sets the sample count, but cost per sample,
  not sample count, was the problem: 1.5 interpolation rounds per pcurve.
- The off-surface projections are real: the local Newton result lies up
  to 0.6 mm from the edge point on P01 and P03, and up to 287 mm on P02
  (Newton stopped at a domain edge), so the global fallback is needed and
  was kept; only its grid is now reused.
- The dense interpolation solve was cheap in time (it skips zero rows) but
  allocated two n x n matrices: up to 128 MB per call.
- None of the 26 files carries `PCURVE` or `DEFINITIONAL_REPRESENTATION`
  entities, so reading the file's pcurves would not have helped this corpus.

## Variants tried

Each variant ran on all 24 loadable files; "same" means volume, area,
triangle count, bounding box, open edges and warnings identical to the
baseline. Times are the parse plus build stage; runs shared the machine,
so expect about 20 % noise.

| Variant | Total s (24 files) | P01 | P02 | P03 | Peak heap, worst file | Result vs baseline | Kept |
|---|---|---|---|---|---|---|---|
| Baseline | 518 | 260.6 | 167.3 | 69.4 | 402 MB | | |
| (a) fit tolerance 1e-4 mm | 272 | 121.5 | 84.0 | 55.3 | 392 MB | **P04 volume +0.38 % (0.41 % off the production converter), open edges 9 to 16; P02 +0.17 %** | no |
| (a) fit tolerance 1e-3 mm | 165 | 54.7 | 52.7 | 48.0 | 389 MB | P02 +0.03 %, open edges 286 to 253; others same | no |
| (b1) skip the global search on the surface | 410 | 242.5 | 120.6 | 30.9 | 402 MB | same | yes |
| (b2) seed grid once per pcurve | 73 | 2.9 | 35.6 | 25.5 | 402 MB | same | yes |
| (b1 + b2) | 48 | 2.2 | 24.4 | 14.2 | 402 MB | same | yes |
| (c) faces in parallel, 16 threads | 155 | 119.8 | 21.7 | 8.6 | **817 MB** (4.6 MB file) | same, also with 1 thread | yes |
| (b1 + b2 + c) | 15.2 | 0.82 | 6.2 | 5.6 | **817 MB** | same | |
| (e) banded interpolation solve | 578 | 306.5 | 178.7 | 75.8 | 403 MB (P09: 148 to 55 MB) | same | yes |
| **(b1 + b2 + c + e), committed** | **15.9** | **1.0** | **6.8** | **6.2** | **402 MB** (P09: 55 MB) | **same, also with 1 thread** | **yes** |
| (b1 + b2 + c + e), 1 thread | 59.3 | 2.8 | 33.8 | 19.1 | 402 MB | same | |
| (a 1e-4) + (b1 + b2 + c) | 9.7 | 0.40 | 3.0 | 5.0 | 392 MB | fails as (a 1e-4) | no |

Why the tolerance change (a) was dropped:

- Tessellation samples each edge once in 3D and shares those points between
  both faces, so a looser pcurve cannot open a crack by itself. It only
  moves the boundary in parameter space, which changes the constrained
  triangulation and which interior grid points fall inside the face.
- That is enough to matter: at 1e-4 mm, P04 gained 7 open edges and 0.38 %
  volume. At 1e-3 mm the same file was fine. A change that is not monotonic
  in its own parameter is not safe to ship.
- Validation accepts 1e-4 mm (`pcurve_tolerance`), so a fit tolerance near
  that also turns the "topology issue" warnings into noise.
- With (b) and (c) the time left in fitting is small; the remaining gain
  (6.8 to 3.0 s on P02) is not worth the risk.

(d), the file's own pcurves, was not tried: no corpus file has any, and
(a) to (c) were enough. It would still help files from systems that do
write them (some exporters do), at the cost of trusting the
exporter's parameterisation, seam branch and orientation.

## Synthetic failure probes

Kernel-written files, then perturbed (36 files). All results are the same
before and after the fix.

| Probe | What was done | Result | Silent? |
|---|---|---|---|
| NURBS with two poles ("vase": a spline revolved to touch the axis at both ends) | exported as a B-spline surface, and as `SURFACE_OF_REVOLUTION` | 0 warnings, valid topology, 0 triangles, **volume 0** | yes |
| Vertex noise 1e-4 to 1e-2 mm on planar, cylindrical, extruded-spline parts | every `VERTEX_POINT` moved, curves and surfaces kept | volumes within 0.01 %, "uv gap" warnings, cracks (197 open edges on a bracket at 1e-2), triangle counts tripled | partly |
| Vertex noise 1e-4 mm on revolved NURBS parts | as above | ring 2738 vs 5154 mm3 (**-47 %**); cup at 1e-2 mm **-1567 mm3** after an automatic inside-out flip; one triangulator assertion caught | yes, only "uv gap" warnings |
| All reals rounded to 3 decimals | cup | 1600 vs 2774 mm3 (**-42 %**), 0 warnings | yes |
| `OFFSET_SURFACE` in place of a cylinder | bracket | face skipped with a warning, shell still flagged closed, 16 open edges, volume +0.3 % | mostly |
| Clean round trips | sphere, torus, extruded spline, filleted bracket, 400-hole plate, ring, cup | 0 warnings, watertight, volumes within tessellation error | n/a |

## Coverage gaps

| Area | Gap | Effect for quoting |
|---|---|---|
| Surfaces | no `OFFSET_SURFACE`, swept surfaces or other types | face skipped, shell stays "closed", volume plausible but wrong |
| Curves | no `PARABOLA`, `HYPERBOLA`, `OFFSET_CURVE_3D`; `COMPOSITE_CURVE` approximated as a polyline | edges dropped or approximated |
| Pcurves | the file's `PCURVE`s are ignored, every pcurve is refitted | slower on B-spline faces; no use of exporter knowledge about seams |
| Tolerances | `UNCERTAINTY_MEASURE_WITH_UNIT` ignored; fixed 1e-6 mm linear tolerance; no gap closing, edge tolerance growth or sewing | loose exporters (corpus files declare 1e-5 to 0.01) crack or fail silently |
| Poles and seams | loop repair handles analytic poles only | B-spline poles give empty faces, volume 0 |
| AP242 tessellated | `TESSELLATED_SHELL`, `TRIANGULATED_FACE` not read | mesh-only AP242 files give "no solid" |
| Large assemblies | `nauo_transform` and `rep_items` scan all entities per occurrence (quadratic); parse holds every entity with owned strings (1.3 GB for 159 MB) | X2 takes 337 s and 2.2 GB even after the fix, and its result is wrong without an error |
| Mass properties | from the tessellation only, no exact B-rep integration | about 0.1 % error, fine for pricing |
| Failure reporting | skipped faces, uv gaps, empty faces and open meshes are warnings; the result is never marked untrustworthy | a wrong volume looks like a right one |
| Product | units only applied when product structure exists; no PMI; no IGES | minor for quoting |

## Fix list, by priority

1. **Mark untrusted results.** Fail or flag the import when any face is
   skipped, a loop has a uv gap above tolerance, a face tessellates empty,
   or the mesh is open after a weld. Cheap, and it turns every silent
   failure above into a loud one.
2. **B-spline poles and seams.** Extend `fix_loop` to degenerate rows of
   B-spline surfaces (the vase probe) and make the noise probes stable.
3. **Gap tolerance.** Read `UNCERTAINTY_MEASURE_WITH_UNIT`, grow vertex and
   edge tolerances to it, and close the uv gaps that cause the 3 cracked
   meshes.
4. **Large assemblies.** Done in the second pass: the product structure
   is indexed once and the parse table is compact (X2: 22 s, 1.4 GB).
   Left: the solids of an assembly are still built one after the other
   (each in parallel over its faces).
5. **`OFFSET_SURFACE`** and an AP242 tessellated-shell fallback.
6. **Use the file's pcurves when present** (falling back to the refit), for
   exporters that write them.
7. Size-relative tessellation chord for quoting meshes (947 000 triangles
   on a 90 mm part is more than pricing needs).

Done in this audit: pcurve-fitting speed and memory (previously item 3 of
the assessment); in the second pass, item 4 and the projection and
tessellation bugs above.

## Shadow-mode decision test

Run the kernel next to the production converter on every upload, without
using its numbers, for the last 500 to 1000 real uploads (not curated),
with a 120 s cap each. Score each file:

| # | Criterion | Pass |
|---|---|---|
| 1 | finished with a solid | at least the production converter's rate |
| 2 | closed and watertight after a 1e-3 mm weld | at least the production converter's rate |
| 3 | volume against the production converter's exact volume | within 0.5 % on at least 99.5 % of files |
| 4 | bounding box against the production converter | within 0.01 mm |
| 5 | silent failure: off by more than 2 % with no fatal error or untrusted flag | zero |
| 6 | time | 95th percentile under 30 s (single thread, as in a browser worker) |

Switch only when all six hold. On this corpus after the fix, criteria 3, 4
and 6 pass, 2 fails (21/24 against 24/24), the large assembly fails 5 and 6,
and 5 cannot be judged until fix list item 1 exists: the synthetic probes
show it would fail today.

## How this was measured

- A throwaway harness outside the repository links the crates by path,
  imports each file in its own process (release build, 300 to 400 s cap),
  tessellates at default and fine settings, welds the mesh to count open
  edges, and counts peak heap with a counting global allocator.
- The production converter's numbers come from its JavaScript build in Node 22,
  one process per file, setting A (0.1 mm absolute deflection, 0.5 rad angular).
- Machine: Ryzen 9 6900HS (16 threads), 63 GB, Windows 11, rustc 1.99.
- Variant runs used temporary environment switches and timers in a scratch
  worktree; only the kept changes were committed. The committed build was
  rerun on all 24 files with 16 threads and with `RAYON_NUM_THREADS=1`; both
  gave output identical to the baseline.
