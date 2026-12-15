# Third-party solver libraries shipped in `solvers/bin`

FIRMA calls these libraries in-process through their C interfaces. They are unmodified binary
builds; FIRMA's own code is under the MIT licence. The licence texts that ship with the builds
are in this folder.

| File(s) | Project | Version | Licence | Licence text |
|---|---|---|---|---|
| `libhighs.dll` | HiGHS | 1.13.1 | MIT | `HiGHS_LICENSE.txt` |
| `libipopt-3.dll` | Ipopt (COIN-OR) | 3.14.19 | Eclipse Public License 2.0 | `Ipopt_LICENSE` |
| `libdmumps.dll`, `libmumps_common.dll`, `libpord.dll`, `libmpiseq.dll` | MUMPS (sequential) | 5.x | CeCILL-C | `MUMPS_seq_LICENSE` |
| `libmetis.dll` | METIS | 5.x | Apache 2.0 | `METIS_LICENSE.txt` |
| `libspral.dll` | SPRAL | | BSD 3-clause | `SPRAL_LICENCE` |
| `libhwloc-15.dll` | hwloc | 2.x | BSD 3-clause | `Hwloc_COPYING` |
| `libopenblas.dll` | OpenBLAS (LP64 build) | 0.3.x | BSD 3-clause | `OpenBLAS32_LICENSE` |
| `libxml2-16.dll` | libxml2 | | MIT | `XML2_Copyright` |
| `libiconv-2.dll` | GNU libiconv | | LGPL 2.1 (dynamically linked, replaceable) | `Libiconv_COPYING` |
| `libblastrampoline-5.dll` | libblastrampoline (JuliaLinearAlgebra) | 5.x | MIT | `libblastrampoline_LICENSE.md` |
| `libz.dll`, `libzlib.dll` | zlib | 1.3 | zlib licence | `zlib_LICENSE` |
| `libgcc_s_seh-1.dll`, `libstdc++-6.dll`, `libgfortran-5.dll`, `libgomp-1.dll`, `libquadmath-0.dll` | GCC runtime libraries | | GPL 3 with the GCC Runtime Library Exception 3.1 | `GCC_COPYING.RUNTIME`, `GCC_COPYING3` |
| `libwinpthread-1.dll` | MinGW-w64 winpthreads | | MIT and BSD-style | `winpthreads_COPYING` |

The Ipopt, MUMPS, METIS, SPRAL, hwloc, OpenBLAS, libxml2, libiconv, libblastrampoline, zlib and
GCC runtime libraries are the Windows builds published by the Julia BinaryBuilder project
(`Ipopt_jll`, `OpenBLAS32_jll` and their dependencies), the same builds JuMP's `Ipopt.jl` uses.
`libhighs.dll` is the build distributed with CasADi 3.8.
