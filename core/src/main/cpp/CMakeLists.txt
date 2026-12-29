cmake_minimum_required(VERSION 3.0)

# Resolve the pinned Mihomo checkout itself, not formatted output from every
# submodule (which may be shallow and have no remote branch refs in CI).
set(MIHOMO_SOURCE "${CMAKE_CURRENT_SOURCE_DIR}/../../foss/golang/clash")
if(NOT EXISTS "${MIHOMO_SOURCE}/.git")
  message(FATAL_ERROR "Mihomo submodule is not initialized; run git submodule update --init --recursive")
endif()
execute_process(
  COMMAND git -C "${MIHOMO_SOURCE}" rev-parse --short=7 HEAD
  RESULT_VARIABLE COMMIT_RESULT
  OUTPUT_VARIABLE COMMIT_HASH
  OUTPUT_STRIP_TRAILING_WHITESPACE
)
if(NOT COMMIT_RESULT EQUAL 0 OR NOT COMMIT_HASH MATCHES "^[0-9a-f]+$")
  message(FATAL_ERROR "Cannot resolve Mihomo HEAD")
endif()

# Prefer known origin refs to preserve the existing version label where possible.
# Checking out a detached pinned revision with zero branches is entirely valid.
execute_process(
  COMMAND git -C "${MIHOMO_SOURCE}" for-each-ref "--contains=HEAD" "--format=%(refname:strip=3)" refs/remotes/origin/
  RESULT_VARIABLE BRANCH_RESULT
  OUTPUT_VARIABLE REMOTE_BRANCHES
  OUTPUT_STRIP_TRAILING_WHITESPACE
)
set(CURRENT_BRANCH "")
if(BRANCH_RESULT EQUAL 0)
  string(REPLACE "\n" ";" BRANCHES "${REMOTE_BRANCHES}")
  foreach(BRANCH IN LISTS BRANCHES)
    if(NOT BRANCH STREQUAL "" AND NOT BRANCH STREQUAL "HEAD")
      set(CURRENT_BRANCH "${BRANCH}")
      break()
    endif()
  endforeach()
endif()
if(CURRENT_BRANCH STREQUAL "")
  execute_process(
    COMMAND git -C "${MIHOMO_SOURCE}" symbolic-ref --quiet --short HEAD
    RESULT_VARIABLE LOCAL_BRANCH_RESULT
    OUTPUT_VARIABLE CURRENT_BRANCH
    OUTPUT_STRIP_TRAILING_WHITESPACE
  )
  if(NOT LOCAL_BRANCH_RESULT EQUAL 0 OR CURRENT_BRANCH STREQUAL "")
    set(CURRENT_BRANCH "detached")
  endif()
endif()

# The value is expanded into a C preprocessor token and then stringized, so
# constrain characters before generating version.h; the actual SHA is unchanged.
string(REGEX REPLACE "[^a-zA-Z0-9_.-]" "_" CURRENT_BRANCH "${CURRENT_BRANCH}")
string(TIMESTAMP COMPILE_TIME "%y%m%d")
set(GIT_VERSION "${CURRENT_BRANCH}_${COMMIT_HASH}_${COMPILE_TIME}")
message(STATUS "git hash= ${COMMIT_HASH}")
message(STATUS "git current branch = ${CURRENT_BRANCH}")
message(STATUS "version info = ${GIT_VERSION}")
configure_file("${CMAKE_CURRENT_SOURCE_DIR}/version.h.in" "${CMAKE_CURRENT_SOURCE_DIR}/version.h" @ONLY)

project(clash-bridge C)


set(CMAKE_POSITION_INDEPENDENT_CODE on)
set(CMAKE_C_FLAGS_RELEASE "${CMAKE_C_FLAGS_RELEASE} -O3")

set(GO_OUTPUT_BASE ${GO_OUTPUT}/${FLAVOR_NAME})

if ("${CMAKE_BUILD_TYPE}" STREQUAL "Debug")
    set(GO_OUTPUT_BASE "${GO_OUTPUT_BASE}Debug")
elseif ("${CMAKE_BUILD_TYPE}" STREQUAL "Release")
    set(GO_OUTPUT_BASE "${GO_OUTPUT_BASE}Release")
elseif ("${CMAKE_BUILD_TYPE}" STREQUAL "RelWithDebInfo")
    set(GO_OUTPUT_BASE "${GO_OUTPUT_BASE}Release")
else ()
    message(FATAL_ERROR "Unknown build type ${CMAKE_BUILD_TYPE}")
endif ()

include_directories("${GO_OUTPUT_BASE}/${CMAKE_ANDROID_ARCH_ABI}")
include_directories("${GO_SOURCE}")

link_directories("${GO_OUTPUT_BASE}/${CMAKE_ANDROID_ARCH_ABI}")

add_library(bridge SHARED main.c jni_helper.c bridge_helper.c)
target_link_libraries(bridge log clash)
