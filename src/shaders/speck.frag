precision highp float;

uniform vec2 size;
uniform float alpha;
uniform vec4 colour;
uniform vec2 centre;
uniform vec2 axis;
uniform vec2 radius;
uniform vec3 make;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

void main() {
    vec2 from = v_coords * size - centre;
    vec2 part = vec2(dot(from, axis), dot(from, vec2(-axis.y, axis.x))) / radius;
    part.y /= max(1.0 - make.y * part.x, 0.2);
    float away = length(part);
    float solid = clamp((1.0 - away) * radius.y + 0.5, 0.0, 1.0);
    float light = pow(clamp(1.0 - away, 0.0, 1.0), 1.5);
    float shade = mix(solid, light, make.x);
    float core = make.z * (1.0 - smoothstep(0.0, 0.6, away));
    gl_FragColor = mix(colour, vec4(1.0), core) * shade * alpha;
}
