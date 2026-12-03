uniform float screen_height; // physical pixels
uniform vec4 canvas_pixels;  // top-left UI origin and physical size
uniform vec4 light_pixels;   // center, radius, corner radius in physical pixels
uniform vec2 animation;      // phase and dark-mode flag

out vec4 frag_color;

float round_edge(vec2 point, vec2 extent, float radius) {
    vec2 q = abs(point - extent * 0.5) - extent * 0.5 + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

float lattice(vec2 cell) {
    vec3 q = fract(vec3(cell.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

float value_noise(vec2 p) {
    vec2 cell = floor(p);
    vec2 uv = fract(p);
    uv = uv * uv * (3.0 - 2.0 * uv);
    return mix(mix(lattice(cell), lattice(cell + vec2(1, 0)), uv.x),
               mix(lattice(cell + vec2(0, 1)), lattice(cell + 1.0), uv.x), uv.y);
}

float flow(vec2 p, vec2 orbit) {
    // Stretch along the diagonal, then bend the domain twice before sampling three broad octaves.
    vec2 q = vec2(dot(p, vec2(1.15, 1.15)), dot(p, vec2(-1.75, 1.75)));
    q += vec2(value_noise(q * 0.61 + orbit * 0.24 + vec2(3.2, 1.1)) - 0.5,
              value_noise(q * 0.66 - orbit * 0.24 + vec2(1.7, 6.3)) - 0.5) * 0.58;
    float bend = value_noise(q * 0.72 + orbit * 0.32 + vec2(8.2, 4.4)) - 0.5;
    q += vec2(bend * 0.38, bend * -0.25);
    return 0.61 * value_noise(q + orbit * 0.27 + vec2(2.7, 4.1))
         + 0.28 * value_noise(q * 1.60 - orbit * 0.30 + vec2(8.5, 3.1))
         + 0.11 * value_noise(q * 2.32 + orbit * 0.35 + vec2(2.2, 11.3));
}

vec2 cell_hash(vec2 cell) {
    return vec2(lattice(cell + vec2(17.2, 7.9)), lattice(cell + vec2(5.3, 29.4)));
}

float water_ridge(vec2 p, vec2 orbit, vec2 seed) {
    vec2 cell = floor(p);
    vec2 uv = fract(p);
    float first = 8.0;
    float second = 8.0;
    for (int y = -1; y <= 1; ++y) {
        for (int x = -1; x <= 1; ++x) {
            vec2 offset = vec2(float(x), float(y));
            vec2 random = cell_hash(cell + offset + seed);
            vec2 sway = vec2(dot(random - 0.5, orbit), dot(random.yx - 0.5, vec2(-orbit.y, orbit.x)));
            vec2 delta = offset - uv + 0.16 + 0.68 * random + 0.23 * sway;
            float d = dot(delta, delta);
            if (d < first) {
                second = first;
                first = d;
            } else if (d < second) {
                second = d;
            }
        }
    }

    // The distance gap stays continuous where the second-nearest feature changes.
    float distance_gap = sqrt(second) - sqrt(first);
    const float ridge_width = 0.45;
    return 1.0 - smoothstep(0.025 * ridge_width, 0.29 * ridge_width, distance_gap);
}

vec4 shallow_water(vec2 p, vec2 orbit, float envelope, float r) {
    vec2 q = vec2(dot(p, vec2(1.0, 0.68)), dot(p, vec2(-0.74, 1.0)));
    vec2 warp = vec2(value_noise(q * 2.45 + vec2(2.1, 5.3) + orbit * 0.34),
                     value_noise(q * 2.20 + vec2(8.7, 3.2) - orbit.yx * 0.29));
    q += (warp - 0.5) * 0.50;

    float main_ridge = water_ridge(q * vec2(3.55, 3.02) + vec2(0.35, 0.79) + orbit * vec2(0.32, 0.23),
                                   orbit.yx, vec2(0.0));
    vec2 cross_flow = vec2(dot(q, vec2(0.86, 0.5)), dot(q, vec2(-0.5, 0.86)));
    float cross_ridge = water_ridge(cross_flow * vec2(3.06, 3.54) - orbit.yx * vec2(0.26, 0.32),
                                    -orbit, vec2(11.0, 25.0));
    float patches = value_noise(q * 4.1 + vec2(2.1, 9.0) + orbit * 0.26);
    // Let long stretches dissolve so the brightest water crests do not all join into cells.
    float main_crest = main_ridge * smoothstep(0.16, 0.65, patches);
    float cross_crest = cross_ridge * 0.65 * smoothstep(0.19, 0.61, 1.0 - patches);
    float crest = main_crest + cross_crest * (1.0 - main_crest);
    crest *= mix(0.70, 1.0, smoothstep(0.0, 0.25, r));

    vec3 sky = vec3(0.219608, 0.741176, 0.972549);
    vec3 cyan = vec3(0.133333, 0.827451, 0.933333);
    vec3 pool = vec3(0.054902, 0.647059, 0.913725);
    vec3 water_white = vec3(0.941176, 0.992157, 1.0);
    vec3 water = mix(sky, cyan, warp.x * 0.52);
    water = mix(water, pool, 0.24 + 0.34 * warp.y);
    float water_alpha = (0.127 + 0.021 * warp.x) * envelope;
    return vec4(mix(water, water_white, crest * 0.79), water_alpha * (1.0 - crest * 0.62));
}

float ign(vec2 pixel) {
    return fract(52.9829189 * fract(dot(pixel, vec2(0.06711056, 0.00583715))));
}

void main() {
    vec2 pixel = vec2(gl_FragCoord.x, screen_height - gl_FragCoord.y);
    vec2 p = (pixel - light_pixels.xy) / light_pixels.z;
    float r = length(p);
    if (r >= 1.0) {
        discard;
    }
    float edge = round_edge(pixel - canvas_pixels.xy, canvas_pixels.zw, light_pixels.w);
    float mask = 1.0 - smoothstep(-1.0, 0.0, edge);
    if (mask <= 0.0) {
        discard;
    }

    float phase = animation.x;
    vec2 orbit = vec2(cos(phase), sin(phase));
    float envelope = 1.0 - smoothstep(0.0, 1.0, r);
    float detail = smoothstep(0.0, 0.32, r);
    float alpha;
    vec3 color;
    if (animation.y > 0.5) {
        float drift = flow(p, orbit);
        float silk = smoothstep(0.15, 0.83, drift);
        float peak = 0.0735 + 0.012 * orbit.y;
        alpha = peak * envelope * mix(1.0, 0.68 + 0.32 * silk, detail);
        color = vec3(0.955, 0.975, 1.0);
    } else {
        vec4 water = shallow_water(p, orbit, envelope, r);
        color = water.rgb;
        alpha = water.a;
    }

    // TPDF coverage dither: two decorrelated IGN samples, fixed in physical screen pixels.
    vec2 grain = floor(pixel);
    float noise = ign(grain) - ign(vec2(grain.y, -grain.x) + vec2(19.0, 73.0));
    alpha = clamp(alpha + noise * (0.75 / 255.0) * smoothstep(0.0, 0.09, envelope), 0.0, 1.0) * mask;
    frag_color = vec4(color * alpha, alpha);
}
