cmake_minimum_required(VERSION 3.28)
project(xwi_engine LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 23)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

# Spike A: frameless D2D window, DWM Mica/rounded corners, DPI, dark/light,
# high contrast, reduced motion, inactive state, spring progress ring.
# This is a measurement target, not the final engine.
add_executable(spike_a WIN32 spike_a/main.cpp)

target_compile_definitions(spike_a PRIVATE
  UNICODE
  _UNICODE
  WIN32_LEAN_AND_MEAN
  NOMINMAX
  _WIN32_WINNT=0x0A00
)

target_link_libraries(spike_a PRIVATE
  d2d1
  dwrite
  dwmapi
  dxgi
  user32
  gdi32
  ole32
  shell32
)

if(MSVC)
  target_compile_options(spike_a PRIVATE /W4 /MT /O1 /GL /EHsc)
  target_link_options(spike_a PRIVATE /LTCG /OPT:REF /OPT:ICF)
endif()

# ---------------------------------------------------------------------------
# Vendored zstd decoder (common + decompress only; no compressor).
# ---------------------------------------------------------------------------
file(GLOB ZSTD_COMMON_SOURCES CONFIGURE_DEPENDS third_party/zstd/common/*.c)
file(GLOB ZSTD_DECOMPRESS_SOURCES CONFIGURE_DEPENDS third_party/zstd/decompress/*.c)
add_library(xwi_zstd STATIC ${ZSTD_COMMON_SOURCES} ${ZSTD_DECOMPRESS_SOURCES})
target_include_directories(xwi_zstd PUBLIC third_party/zstd)
target_compile_definitions(xwi_zstd PRIVATE ZSTD_DISABLE_ASM ZSTD_LEGACY_SUPPORT=0)
if(MSVC)
  target_compile_options(xwi_zstd PRIVATE /W0 /MT)
endif()

# ---------------------------------------------------------------------------
# xWI runtime: installer / uninstaller stub. `xwi build` patches the plan and
# icon resources and appends the payload overlay, then signs the result.
# ---------------------------------------------------------------------------
add_executable(xwi_rt WIN32
  rt/common.cpp
  rt/plan.cpp
  rt/archive.cpp
  rt/dat.cpp
  rt/install.cpp
  rt/ui.cpp
  rt/main.cpp
  rt/xwi_rt.rc
)

target_include_directories(xwi_rt PRIVATE rt)
target_compile_definitions(xwi_rt PRIVATE
  UNICODE
  _UNICODE
  WIN32_LEAN_AND_MEAN
  NOMINMAX
  _WIN32_WINNT=0x0A00
)
target_link_libraries(xwi_rt PRIVATE
  xwi_zstd
  d2d1
  dwrite
  dwmapi
  dxgi
  windowscodecs
  oleacc
  oleaut32
  user32
  gdi32
  ole32
  shell32
  advapi32
  oleaut32
  uuid
  propsys
  winmm
)

if(MSVC)
  target_compile_options(xwi_rt PRIVATE /W4 /MT /O2 /EHsc /utf-8)
  target_link_options(xwi_rt PRIVATE /OPT:REF /OPT:ICF)
endif()

