#import <Foundation/Foundation.h>
#import <PDFKit/PDFKit.h>
#include <termios.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <unistd.h>

// Use Darwin's own terminal layout and constants, including on arm64.
void *leaf_raw(int fd) {
    struct termios *saved = malloc(sizeof(*saved));
    if (!saved || tcgetattr(fd, saved)) { free(saved); return NULL; }
    struct termios raw = *saved;
    cfmakeraw(&raw);
    raw.c_cc[VTIME] = 2;
    raw.c_cc[VMIN] = 0;
    if (tcsetattr(fd, TCSANOW, &raw)) { free(saved); return NULL; }
    return saved;
}
void leaf_restore(int fd, void *saved) {
    tcsetattr(fd, TCSANOW, saved);
    free(saved);
}
int leaf_size(int fd, struct winsize *size) { return ioctl(fd, TIOCGWINSZ, size); }

// Each Rust Document owns one retained PDFDocument. All temporary Cocoa
// objects are drained per operation, also on the prefetch thread.
void *leaf_open(const char *path) {
    @autoreleasepool {
        NSString *name = [[NSFileManager defaultManager] stringWithFileSystemRepresentation:path length:strlen(path)];
        PDFDocument *doc;
        if ([name hasPrefix:@"/dev/fd/"]) {
            // Darwin's /dev/fd duplicates a file description, including its
            // seek offset. Use positioned reads for the anonymous SSH copy.
            int fd = [[name lastPathComponent] intValue];
            struct stat st;
            if (fstat(fd,&st) || st.st_size <= 0) return NULL;
            NSMutableData *bytes = [NSMutableData dataWithLength:(NSUInteger)st.st_size];
            for (NSUInteger pos=0; pos<bytes.length;) {
                ssize_t n = pread(fd, (char *)bytes.mutableBytes + pos, MIN(bytes.length-pos, 1048576), pos);
                if (n<=0) return NULL;
                pos += n;
            }
            doc = [[PDFDocument alloc] initWithData:bytes];
        } else {
            doc = [[PDFDocument alloc] initWithURL:[NSURL fileURLWithPath:name]];
        }
        if (!doc || doc.isLocked) return NULL;
        return (__bridge_retained void *)doc;
    }
}
void leaf_close(void *ptr) { @autoreleasepool { (void)CFBridgingRelease(ptr); } }
size_t leaf_count(void *ptr) { @autoreleasepool { return [(__bridge PDFDocument *)ptr pageCount]; } }

int leaf_dimensions(void *ptr, size_t i, double *width, double *height) {
    @autoreleasepool {
        PDFPage *page = [(__bridge PDFDocument *)ptr pageAtIndex:i];
        CGPDFPageRef ref = page.pageRef;
        if (!ref) return 0;
        CGRect box = CGPDFPageGetBoxRect(ref,kCGPDFCropBox);
        BOOL rotated = CGPDFPageGetRotationAngle(ref)%180 != 0;
        *width = rotated ? box.size.height : box.size.width;
        *height = rotated ? box.size.width : box.size.height;
        return 1;
    }
}

int leaf_draw(void *ptr, size_t i, uint32_t *pixels, size_t w, size_t h,
              size_t fullW, size_t fullH, size_t x, size_t y) {
    @autoreleasepool {
        PDFPage *page = [(__bridge PDFDocument *)ptr pageAtIndex:i];
        CGPDFPageRef ref = page.pageRef;
        if (!ref) return 0;
        CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
        CGContextRef ctx = CGBitmapContextCreate(pixels,w,h,8,w*4,space,
            kCGBitmapByteOrder32Little | kCGImageAlphaNoneSkipFirst);
        CGColorSpaceRelease(space);
        if (!ctx) return 0;
        CGContextSetRGBFillColor(ctx,1,1,1,1);
        CGContextFillRect(ctx,CGRectMake(0,0,w,h));
        CGContextTranslateCTM(ctx,-(CGFloat)x,(CGFloat)h-(CGFloat)fullH+(CGFloat)y);
        CGRect crop = CGPDFPageGetBoxRect(ref,kCGPDFCropBox);
        BOOL rotated = CGPDFPageGetRotationAngle(ref)%180 != 0;
        CGContextScaleCTM(ctx,fullW/(rotated?crop.size.height:crop.size.width),
                             fullH/(rotated?crop.size.width:crop.size.height));
        [page drawWithBox:kPDFDisplayBoxCropBox toContext:ctx];
        CGContextFlush(ctx);
        CGContextRelease(ctx);
        return 1;
    }
}

typedef void (*Emit)(void *, const char *, size_t, size_t);
static void visit(PDFDocument *doc, PDFOutline *parent, size_t depth,
                  NSUInteger *budget, Emit emit, void *state) {
    if (depth>64) return;
    for (NSUInteger i=0; i<parent.numberOfChildren && *budget>0; ++i) {
        @autoreleasepool {
            --*budget;
            PDFOutline *item = [parent childAtIndex:i];
            PDFDestination *dest = item.destination;
            if (!dest && [item.action isKindOfClass:PDFActionGoTo.class])
                dest = ((PDFActionGoTo *)item.action).destination;
            NSUInteger index = dest.page ? [doc indexForPage:dest.page] : NSNotFound;
            emit(state,(item.label ?: @"").UTF8String,depth,index<doc.pageCount ? index+1 : 0);
            visit(doc,item,depth+1,budget,emit,state);
        }
    }
}
void leaf_outline(void *ptr, Emit emit, void *state) {
    @autoreleasepool {
        PDFDocument *doc = (__bridge PDFDocument *)ptr;
        NSUInteger budget = 50000;
        visit(doc,doc.outlineRoot,0,&budget,emit,state);
    }
}
void leaf_text(void *ptr, Emit emit, void *state) {
    PDFDocument *doc = (__bridge PDFDocument *)ptr;
    @autoreleasepool {
        for (NSUInteger i=0; i<doc.pageCount; ++i) {
            @autoreleasepool {
                NSString *text = [doc pageAtIndex:i].string ?: @"";
                emit(state,text.UTF8String,0,i+1);
            }
        }
    }
}
