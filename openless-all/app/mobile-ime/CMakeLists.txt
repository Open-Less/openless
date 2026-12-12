cmake_minimum_required(VERSION 3.16)
project(openless_rime LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
if(NOT OPENLESS_RIME_PREFIX)
  message(FATAL_ERROR "Build scripts/build-mobile-rime.py first and set OPENLESS_RIME_PREFIX")
endif()
add_library(openless_rime_engine STATIC rime_engine.cpp)
set_target_properties(openless_rime_engine PROPERTIES POSITION_INDEPENDENT_CODE ON)
if(NOT OPENLESS_RIME_SOURCE OR NOT OPENLESS_BOOST_SOURCE)
  message(FATAL_ERROR "Pinned librime C++ source and Boost headers required for span queries")
endif()
target_include_directories(openless_rime_engine PUBLIC ${CMAKE_CURRENT_SOURCE_DIR} ${OPENLESS_RIME_PREFIX}/include
  ${OPENLESS_RIME_SOURCE}/include ${OPENLESS_RIME_SOURCE}/src ${OPENLESS_RIME_BUILD}/src ${OPENLESS_BOOST_SOURCE})
target_link_libraries(openless_rime_engine PUBLIC
  ${OPENLESS_RIME_PREFIX}/lib/librime.a
  ${OPENLESS_RIME_PREFIX}/lib/libyaml-cpp.a
  ${OPENLESS_RIME_PREFIX}/lib/libleveldb.a
  ${OPENLESS_RIME_PREFIX}/lib/libopencc.a
  ${OPENLESS_RIME_PREFIX}/lib/libmarisa.a)
if(EXISTS "${OPENLESS_RIME_PREFIX}/openless-octagram.enabled")
  target_compile_definitions(openless_rime_engine PRIVATE OPENLESS_OCTAGRAM=1)
endif()
if(ANDROID OR OPENLESS_PREDICTION_DB)
  target_sources(openless_rime_engine PRIVATE ${OPENLESS_PREDICT_SOURCE}/src/predict_db.cc)
  target_compile_definitions(openless_rime_engine PRIVATE OPENLESS_PREDICT_DB=1)
  target_include_directories(openless_rime_engine PRIVATE ${OPENLESS_PREDICT_SOURCE}/src
    ${OPENLESS_RIME_SOURCE}/include ${OPENLESS_RIME_SOURCE}/src ${OPENLESS_RIME_BUILD}/src
    ${OPENLESS_BOOST_SOURCE})
endif()
if(ANDROID)
  # Retain Android's existing optional stroke/English schemas; enabling Harmony's
  # prediction DB must not change its legacy schema deployment list.
  target_compile_definitions(openless_rime_engine PRIVATE OPENLESS_PREDICT=1)
  add_library(openless_rime SHARED android_jni.cpp)
  target_link_libraries(openless_rime PRIVATE openless_rime_engine ${CMAKE_DL_LIBS})
endif()
