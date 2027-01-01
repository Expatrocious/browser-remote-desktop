layout(binding = 0) uniform sampler2D desk;
layout(location = 0) uniform ivec2 size;

vec3 px(ivec2 p) { return texelFetch(desk, clamp(p, ivec2(0), size - 1), 0).rgb; }

// BT.709, limited range, as every browser reads it
const vec3 Y = vec3(0.2126, 0.7152, 0.0722);

int luma_of(vec3 c) { return int(round(16.0 + 219.0 * dot(c, Y))); }

// a colour sample sits on the left pixel of its square, between the two rows
ivec2 chroma_of(vec3 l, vec3 a, vec3 b, vec3 m, vec3 c, vec3 d) {
    vec3 mean = (l + 2.0 * a + b + m + 2.0 * c + d) / 8.0;
    float y = dot(mean, Y);
    return ivec2(round(128.0 + 224.0 * vec2((mean.b - y) / 1.8556, (mean.r - y) / 1.5748)));
}
