precision highp float;

uniform vec2 size;
uniform float alpha;
uniform vec4 colour;
uniform vec4 middle;
uniform vec4 last;
uniform vec2 across;
uniform vec4 shape;
uniform float radius;
uniform vec4 hole;
uniform float inner;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

float outside(vec2 at, vec4 area, float corner) {
    vec2 half_size = area.zw * 0.5;
    vec2 past = abs(at - area.xy - half_size) - half_size + corner;
    return length(max(past, 0.0)) + min(max(past.x, past.y), 0.0) - corner;
}

vec4 painted(vec2 at) {
    float reach = max(dot(abs(across), shape.zw), 1.0);
    float along = clamp(dot(at - shape.xy - shape.zw * 0.5, across) / reach + 0.5, 0.0, 1.0);
    vec4 early = mix(colour, middle, min(along * 2.0, 1.0));
    return mix(early, last, max(along * 2.0 - 1.0, 0.0));
}

void main() {
    vec2 at = v_coords * size;
    float whole = clamp(0.5 - outside(at, shape, radius), 0.0, 1.0);
    float empty = clamp(0.5 - outside(at, hole, inner), 0.0, 1.0);
    gl_FragColor = painted(at) * whole * (1.0 - empty) * alpha;
}
