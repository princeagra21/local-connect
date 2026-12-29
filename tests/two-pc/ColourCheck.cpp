// Standalone x64 C++17 verification of the optimized desktop conversion.
// Reference equations intentionally use single-pixel indexing and integer math.
#include "../../crates/platform-windows/src/colour.h"
#include <cstdint>
#include <vector>
#include <cstdio>
#include <random>
#include <stdexcept>
using Bytes = std::vector<uint8_t>;
int main() {
    std::mt19937 gen(12);
    for (int w : {2,4,6,8,10,12,14,16,62,64,854,1366,1920}) {
        int h = w == 1920 ? 1080 : 66;
        Bytes source(w*h*4), yuv(w*h*3/2), expected(yuv.size());
        for (auto& v : source) v=uint8_t(gen());
        for(int y=0;y<h;y++) for(int x=0;x<w;x++){
            int k=y*w+x;
            auto p=&source[4*k];
            expected[k]=uint8_t((25*p[0]+129*p[1]+66*p[2]+128)/256+16);
            if(!(x%2 || y%2)){
                int b=0,g=0,r=0;
                for(int j:{k,k+1,k+w,k+w+1}){
                    b+=source[j*4];g+=source[j*4+1];r+=source[j*4+2];
                }
                int uv=w*h+(y/2)*w+x;
                expected[uv]=uint8_t((112*b-74*g-38*r+512+128*1024)/1024);
                expected[uv+1]=uint8_t((-18*b-94*g+112*r+512+128*1024)/1024);
            }
        }
        colour::toNv12(source.data(),yuv.data(),w,h);
        if(yuv!=expected) throw std::runtime_error("NV12 luma or chroma mismatch");
        for(int pad : {0,2,16}) {
            int stride=w+pad, rows=h+pad;
            Bytes nv(stride*rows*3/2+1);
            for(auto& v:nv) v=uint8_t(gen());
            Bytes out(w*h*4+2,42), ref=out;
            auto p=nv.data()+1;
            auto clipped=[](int value){return uint8_t(std::clamp(value>>8,0,255));};
            for(int y=0;y<h;y++) for(int x=0;x<w;x++){
                auto q=&ref[1+(y*w+x)*4];
                int c=(p[y*stride+x]-16)*298+128;
                int uv=(rows+y/2)*stride+x-x%2, d=p[uv]-128, e=p[uv+1]-128;
                q[0]=clipped(c+516*d);
                q[1]=clipped(c-100*d-208*e);
                q[2]=clipped(c+409*e);
                q[3]=255;
            }
            colour::fromNv12(p,out.data()+1,w,h,stride,rows);
            if(ref!=out) throw std::runtime_error("BGRA mismatch or boundary write");
        }
        std::printf("PASS %dx%d   NV12 and unaligned BGRA, 3 strides\n",w,h);
    }
}
