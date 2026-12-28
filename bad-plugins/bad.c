/* A tiny OpenFX filter that misbehaves in one chosen way, to prove that the
 * bench notices. Written from the OpenFX 1.5.1 headers and specification.
 *
 * The bench compiles it once per KIND. GOOD is the control: a correct filter
 * that multiplies the picture by the "gain" parameter. */
#include <math.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include "ofxImageEffect.h"

enum {
  GOOD,
  CRASH_LOAD,
  CRASH_RENDER,
  HANG,
  RETURN_ERROR,
  OVERRUN,
  EMPTY,
  NOT_A_NUMBER,
  SMALL_AREA,
  EARLY_EXIT,
  CRASH_UNLOAD,
  CRASH_UNLOAD_LATE,
  CRASH_REPEAT,
  UNSTABLE,
  DEAF
};

static OfxHost *gHost;
static const OfxPropertySuiteV1 *gProp;
static const OfxImageEffectSuiteV1 *gEffect;
static const OfxParameterSuiteV1 *gParam;
static int renders;

/* What a bad pointer does. Writing through one is something a compiler may
 * silently drop. */
static void crash(void) { raise(SIGSEGV); }

/* The number at the end of the real name of this run's output folder, which the
 * bench counts up from 0 for each plug-in. -1 if it cannot be found. */
static int runNumber(void) {
  char line[8192], root[4096], place[4096];
  int number = -1;
  FILE *mounts = fopen("/proc/self/mountinfo", "r");
  while (mounts && fgets(line, sizeof line, mounts))
    if (sscanf(line, "%*s %*s %*s %4095s %4095s", root, place) == 2 && !strcmp(place, "/out")) {
      const char *dash = strrchr(root, '-');
      if (dash) number = atoi(dash + 1);
    }
  if (mounts) fclose(mounts);
  return number;
}

static OfxStatus describe(OfxImageEffectHandle effect) {
  OfxPropertySetHandle props;
  gEffect->getPropertySet(effect, &props);
  gProp->propSetString(props, kOfxPropLabel, 0, "Bad plug-in");
  gProp->propSetString(props, kOfxImageEffectPropSupportedContexts, 0,
                       kOfxImageEffectContextFilter);
  gProp->propSetString(props, kOfxImageEffectPropSupportedPixelDepths, 0,
                       kOfxBitDepthFloat);
  return kOfxStatOK;
}

static OfxStatus describeInContext(OfxImageEffectHandle effect) {
  OfxPropertySetHandle props;
  const char *clips[] = {kOfxImageEffectOutputClipName,
                         kOfxImageEffectSimpleSourceClipName};
  for (int i = 0; i < 2; i++) {
    gEffect->clipDefine(effect, clips[i], &props);
    gProp->propSetString(props, kOfxImageEffectPropSupportedComponents, 0,
                         kOfxImageComponentRGBA);
  }
  OfxParamSetHandle params;
  gEffect->getParamSet(effect, &params);
  gParam->paramDefine(params, kOfxParamTypeDouble, "gain", &props);
  gProp->propSetDouble(props, kOfxParamPropDefault, 0, 0.5);
  gProp->propSetDouble(props, kOfxParamPropMin, 0, 0.0);
  gProp->propSetDouble(props, kOfxParamPropMax, 0, 1.0);
  gProp->propSetDouble(props, kOfxParamPropDisplayMin, 0, 0.0);
  gProp->propSetDouble(props, kOfxParamPropDisplayMax, 0, 1.0);
  return kOfxStatOK;
}

static OfxStatus smallArea(OfxImageEffectHandle effect, OfxPropertySetHandle in,
                           OfxPropertySetHandle out) {
  OfxImageClipHandle clip;
  OfxTime time;
  OfxRectD area;
  gProp->propGetDouble(in, kOfxPropTime, 0, &time);
  gEffect->clipGetHandle(effect, kOfxImageEffectSimpleSourceClipName, &clip, NULL);
  if (gEffect->clipGetRegionOfDefinition(clip, time, &area) != kOfxStatOK)
    return kOfxStatFailed;
  area.x2 = area.x1 + (area.x2 - area.x1) / 2;
  area.y2 = area.y1 + (area.y2 - area.y1) / 2;
  gProp->propSetDoubleN(out, kOfxImageEffectPropRegionOfDefinition, 4, &area.x1);
  return kOfxStatOK;
}

static OfxStatus render(OfxImageEffectHandle effect, OfxPropertySetHandle in) {
  renders++;
  if (KIND == CRASH_RENDER) crash();
  if (KIND == RETURN_ERROR) return kOfxStatFailed;
  if (KIND == EARLY_EXIT) _exit(0);
  if (KIND == EMPTY) return kOfxStatOK;
  while (KIND == HANG) sleep(1);

  OfxTime time;
  OfxRectI window;
  gProp->propGetDouble(in, kOfxPropTime, 0, &time);
  gProp->propGetIntN(in, kOfxImageEffectPropRenderWindow, 4, &window.x1);

  double gain = 0.5;
  if (KIND != DEAF) {
    OfxParamSetHandle params;
    OfxParamHandle param;
    gEffect->getParamSet(effect, &params);
    gParam->paramGetHandle(params, "gain", &param, NULL);
    gParam->paramGetValueAtTime(param, time, &gain);
  }
  if (KIND == NOT_A_NUMBER) gain = nan("");
  if (KIND == UNSTABLE) {
    struct timespec now;
    clock_gettime(CLOCK_REALTIME, &now);
    gain = 0.2 + (now.tv_nsec / 1000 % 1000) / 2000.0;
  }

  OfxImageClipHandle clip;
  OfxPropertySetHandle src, dst;
  gEffect->clipGetHandle(effect, kOfxImageEffectSimpleSourceClipName, &clip, NULL);
  if (gEffect->clipGetImage(clip, time, NULL, &src) != kOfxStatOK)
    return kOfxStatFailed;
  gEffect->clipGetHandle(effect, kOfxImageEffectOutputClipName, &clip, NULL);
  if (gEffect->clipGetImage(clip, time, NULL, &dst) != kOfxStatOK) {
    gEffect->clipReleaseImage(src);
    return kOfxStatFailed;
  }
  void *srcData, *dstData;
  int srcRow, dstRow;
  OfxRectI srcBounds, dstBounds;
  gProp->propGetPointer(src, kOfxImagePropData, 0, &srcData);
  gProp->propGetPointer(dst, kOfxImagePropData, 0, &dstData);
  gProp->propGetInt(src, kOfxImagePropRowBytes, 0, &srcRow);
  gProp->propGetInt(dst, kOfxImagePropRowBytes, 0, &dstRow);
  gProp->propGetIntN(src, kOfxImagePropBounds, 4, &srcBounds.x1);
  gProp->propGetIntN(dst, kOfxImagePropBounds, 4, &dstBounds.x1);

  for (int y = window.y1; y < window.y2; y++) {
    const float *s = (const float *)((char *)srcData + (ptrdiff_t)(y - srcBounds.y1) * srcRow) +
                     4 * (window.x1 - srcBounds.x1);
    float *d = (float *)((char *)dstData + (ptrdiff_t)(y - dstBounds.y1) * dstRow) +
               4 * (window.x1 - dstBounds.x1);
    for (int x = window.x1; x < window.x2; x++, s += 4, d += 4) {
      for (int c = 0; c < 3; c++) d[c] = (float)(s[c] * gain);
      d[3] = s[3];
    }
    /* A picture two pixels wider than the one the host gave us. */
    if (KIND == OVERRUN)
      for (int i = 0; i < 8; i++) d[i] = 1.0f;
  }
  gEffect->clipReleaseImage(src);
  gEffect->clipReleaseImage(dst);
  return kOfxStatOK;
}

static OfxStatus mainEntry(const char *action, const void *handle, OfxPropertySetHandle in,
                           OfxPropertySetHandle out) {
  OfxImageEffectHandle effect = (OfxImageEffectHandle)handle;
  if (!strcmp(action, kOfxActionLoad)) {
    if (KIND == CRASH_LOAD) crash();
    gProp = gHost->fetchSuite(gHost->host, kOfxPropertySuite, 1);
    gEffect = gHost->fetchSuite(gHost->host, kOfxImageEffectSuite, 1);
    gParam = gHost->fetchSuite(gHost->host, kOfxParameterSuite, 1);
    return gProp && gEffect && gParam ? kOfxStatOK : kOfxStatErrMissingHostFeature;
  }
  if (!strcmp(action, kOfxActionUnload)) {
    if (KIND == CRASH_UNLOAD) crash();
    if (KIND == CRASH_UNLOAD_LATE && renders > 1) crash();
    /* The repeat check is run 6, after all the pictures it is compared with. */
    if (KIND == CRASH_REPEAT && runNumber() >= 6) crash();
    return kOfxStatOK;
  }
  if (!strcmp(action, kOfxActionDescribe)) return describe(effect);
  if (!strcmp(action, kOfxImageEffectActionDescribeInContext))
    return describeInContext(effect);
  if (KIND == SMALL_AREA && !strcmp(action, kOfxImageEffectActionGetRegionOfDefinition))
    return smallArea(effect, in, out);
  if (!strcmp(action, kOfxImageEffectActionRender)) return render(effect, in);
  return kOfxStatReplyDefault;
}

static void setHost(OfxHost *host) { gHost = host; }

static OfxPlugin plugin = {kOfxImageEffectPluginApi, 1, "openfx-testbench.bad", 1, 0,
                           setHost, mainEntry};

OfxExport int OfxGetNumberOfPlugins(void) { return 1; }
OfxExport OfxPlugin *OfxGetPlugin(int nth) { return nth == 0 ? &plugin : NULL; }
