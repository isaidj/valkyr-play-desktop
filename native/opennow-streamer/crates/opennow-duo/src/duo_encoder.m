// Only the Duo worker touches these objects. Never wait for VT on the decode callback.
#import <Foundation/Foundation.h>
#import <VideoToolbox/VideoToolbox.h>

typedef struct {
    VTCompressionSessionRef codec;
    VTPixelTransferSessionRef scale;
    size_t width, height;
    int rate;
    CMSampleBufferRef sample;
} DuoVT;

static void encoded(void *ref, void *source, OSStatus status, VTEncodeInfoFlags flags,
                    CMSampleBufferRef sample) {
    (void)source;
    (void)flags;
    DuoVT *vt = ref;
    if (!status && sample && CMSampleBufferDataIsReady(sample))
        vt->sample = (CMSampleBufferRef)CFRetain(sample);
}

void duo_vt_destroy(DuoVT *vt) {
    if (!vt) return;
    if (vt->codec) {
        VTCompressionSessionInvalidate(vt->codec);
        CFRelease(vt->codec);
    }
    if (vt->scale) CFRelease(vt->scale);
    if (vt->sample) CFRelease(vt->sample);
    free(vt);
}

DuoVT *duo_vt_create(CVPixelBufferRef image) {
    @autoreleasepool {
        size_t w = CVPixelBufferGetWidth(image), h = CVPixelBufferGetHeight(image);
        if (!w || !h) return NULL;
        // Baseline 3.1 at 60 fps: <= 1800 macroblocks per frame including padding.
        double factor = MIN(1., MIN(896./w, 504./h));
        int width = ((int)(w * factor)) & ~1, height = ((int)(h * factor)) & ~1;
        if (width < 64 || height < 64) return NULL;
        DuoVT *vt = calloc(1, sizeof(*vt));
        if (!vt) return NULL;
        vt->width = w;
        vt->height = h;
        NSDictionary *spec = @{
            (__bridge NSString *)kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: @YES,
            (__bridge NSString *)kVTVideoEncoderSpecification_EnableLowLatencyRateControl: @YES
        };
        NSDictionary *attrs = @{
            (__bridge NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange),
            (__bridge NSString *)kCVPixelBufferIOSurfacePropertiesKey: @{}
        };
        OSStatus err = VTCompressionSessionCreate(NULL,width,height,kCMVideoCodecType_H264,
            (__bridge CFDictionaryRef)spec,(__bridge CFDictionaryRef)attrs,NULL,encoded,vt,&vt->codec);
        if (!err) err = VTPixelTransferSessionCreate(NULL,&vt->scale);
        if (!err) err = VTSessionSetProperties(vt->codec, (__bridge CFDictionaryRef)@{
            (__bridge NSString *)kVTCompressionPropertyKey_ProfileLevel: (__bridge NSString *)kVTProfileLevel_H264_Baseline_3_1,
            (__bridge NSString *)kVTCompressionPropertyKey_RealTime: @YES,
            (__bridge NSString *)kVTCompressionPropertyKey_AllowFrameReordering: @NO,
            (__bridge NSString *)kVTCompressionPropertyKey_ExpectedFrameRate: @60,
            (__bridge NSString *)kVTCompressionPropertyKey_MaxKeyFrameInterval: @120
        });
        if (!err) err = VTCompressionSessionPrepareToEncodeFrames(vt->codec);
        if (err) {
            duo_vt_destroy(vt);
            return NULL;
        }
        return vt;
    }
}

// Convert AVCC to Annex B. Parameter sets always precede an IDR.
static bool append(uint8_t *dst, size_t cap, size_t *pos, const uint8_t *src, size_t n) {
    if (!src || !n || cap - *pos < 4 || n > cap - *pos - 4) return false;
    memcpy(dst+*pos, "\0\0\0\1", 4);
    memcpy(dst+*pos+4, src, n);
    *pos += n+4;
    return true;
}

static size_t annexB(CMSampleBufferRef sample, uint8_t *dst, size_t cap, bool *idr) {
    CMFormatDescriptionRef fmt = CMSampleBufferGetFormatDescription(sample);
    CMBlockBufferRef data = CMSampleBufferGetDataBuffer(sample);
    if (!fmt || !data) return 0;
    size_t sets = 0, pos = 0;
    int header = 0;
    if (CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fmt,0,NULL,NULL,&sets,&header)
        || header != 4 || sets < 2) return 0;
    size_t len = CMBlockBufferGetDataLength(data);
    if (!len || len > cap) return 0;
    NSMutableData *copy = [NSMutableData dataWithLength:len];
    if (CMBlockBufferCopyDataBytes(data,0,len,copy.mutableBytes)) return 0;
    const uint8_t *bytes = copy.bytes;
    *idr = false;
    for (size_t i=0; i<len;) {
        if (len-i < 5) return 0;
        uint32_t n;
        memcpy(&n,bytes+i,4);
        n = CFSwapInt32BigToHost(n);
        i += 4;
        if (!n || n > len-i) return 0;
        if ((bytes[i]&31)==5 && !*idr) {
            for (size_t j=0;j<sets;j++) {
                const uint8_t *ps;
                size_t sz;
                if (CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fmt,j,&ps,&sz,NULL,NULL)
                    || !append(dst,cap,&pos,ps,sz)) return 0;
                if (!j && (sz < 4 || ps[1] != 66 || ps[3] > 31)) return 0;
            }
            *idr = true;
        }
        if (!append(dst,cap,&pos,bytes+i,n)) return 0;
        i += n;
    }
    return pos;
}

size_t duo_vt_encode(DuoVT *vt, CVPixelBufferRef image, int64_t pts, int rate, bool force,
                     uint8_t *dst, size_t cap, bool *idr) {
    @autoreleasepool {
        OSType format = CVPixelBufferGetPixelFormatType(image);
        if ((format != kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange &&
             format != kCVPixelFormatType_420YpCbCr8BiPlanarFullRange) ||
            CVPixelBufferGetWidth(image)!=vt->width || CVPixelBufferGetHeight(image)!=vt->height)
            return 0;
        if (rate != vt->rate) {
            if (VTSessionSetProperty(vt->codec,kVTCompressionPropertyKey_AverageBitRate,
                                     (__bridge CFNumberRef)@(rate))) return 0;
            vt->rate = rate;
        }
        CVPixelBufferPoolRef pool = VTCompressionSessionGetPixelBufferPool(vt->codec);
        CVPixelBufferRef scaled = NULL;
        if (!pool || CVPixelBufferPoolCreatePixelBuffer(NULL,pool,&scaled)) return 0;
        OSStatus err = VTPixelTransferSessionTransferImage(vt->scale,image,scaled);
        NSDictionary *options = force ? @{(__bridge NSString *)kVTEncodeFrameOptionKey_ForceKeyFrame:@YES} : nil;
        if (!err) err = VTCompressionSessionEncodeFrame(vt->codec,scaled,CMTimeMake(pts,90000),
            kCMTimeInvalid,(__bridge CFDictionaryRef)options,NULL,NULL);
        CVPixelBufferRelease(scaled);
        if (!err) err = VTCompressionSessionCompleteFrames(vt->codec,kCMTimeInvalid);
        if (err || !vt->sample) return 0;
        size_t n = annexB(vt->sample,dst,cap,idr);
        CFRelease(vt->sample);
        vt->sample = NULL;
        return n;
    }
}
