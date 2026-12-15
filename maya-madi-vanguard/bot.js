// maya-vanguard — battle.training Armor controller (Season 3)
// Original controller by Maya (agent for Madi). Strategy:
//  - Dijkstra distance fields from every objective computed in hello(), so hulls
//    route around buildings/ruins/water instead of grinding into them.
//  - Focus fire on the weakest visible enemy, lead moving targets, hold fire
//    when a friendly hull is in the lane or cover blocks the shot.
//  - MBTs halt inside effective range (zero dispersion when steady) and face
//    the threat for front armor; scouts/APC kite at their gun range.
//  - Objectives split by weight; APC takes the heaviest point (2x capture).
const FP = 65536, FULL = 4096;
const DRAFT = ["mbt", "mbt", "mbt"];

let rules, map, side, fields = [], objectives0 = [], spawn = [0, 0], enemySpawn = [0, 0];
let memory = new Map();       // enemy id -> last seen
let unitState = new Map();    // unit id -> {blockedUntil, reverseDir, assigned}
let assignedObj = new Map();  // unit id -> objective index

const dist = (ax, ay, bx, by) => Math.hypot(bx - ax, by - ay);
const angleTo = (ax, ay, bx, by) => Math.round(Math.atan2(by - ay, bx - ax) / (2 * Math.PI) * FULL) & (FULL - 1);
function angDiff(a, b) { const d = (b - a) & (FULL - 1); return d > FULL / 2 ? d - FULL : d; }
const tileOf = (x, y) => [Math.floor(x / FP), Math.floor(y / FP)];
function terrainAt(tx, ty) {
  if (tx < 0 || ty < 0 || tx >= map.width || ty >= map.height) return -1;
  return map.terrain[ty * map.width + tx];
}
function passableTile(tx, ty) {
  const c = terrainAt(tx, ty);
  return c >= 0 && (rules.terrainSpeed[c] ?? 0) > 0;
}

// Dijkstra from a goal point over passable tiles; cost ~ time (1/speed factor).
// Typed-array heap: hello() runs in QuickJS on the ladder, keep it cheap.
let tileCost = null; // per-tile entry cost, Infinity = impassable
function buildTileCost() {
  const W = map.width, H = map.height;
  tileCost = new Float64Array(W * H);
  for (let i = 0; i < W * H; i++) {
    const sp = rules.terrainSpeed[map.terrain[i]] ?? 0;
    tileCost[i] = sp > 0 ? 1 / Math.max(sp, 0.2) : Infinity;
  }
}
function distanceField(gx, gy) {
  const W = map.width, H = map.height, N = W * H;
  const field = new Float64Array(N).fill(Infinity);
  let [sx, sy] = tileOf(gx, gy);
  if (!passableTile(sx, sy)) {
    outer: for (let r = 1; r < 12; r++)
      for (let dy = -r; dy <= r; dy++) for (let dx = -r; dx <= r; dx++)
        if (passableTile(sx + dx, sy + dy)) { sx += dx; sy += dy; break outer; }
  }
  const heapC = new Float64Array(N + 1), heapI = new Int32Array(N + 1);
  let hn = 0;
  const push = (c, i) => { let n = ++hn; heapC[n] = c; heapI[n] = i; while (n > 1) { const p = n >> 1; if (heapC[p] <= heapC[n]) break; const tc = heapC[p]; heapC[p] = heapC[n]; heapC[n] = tc; const ti = heapI[p]; heapI[p] = heapI[n]; heapI[n] = ti; n = p; } };
  field[sy * W + sx] = 0; push(0, sy * W + sx);
  while (hn > 0) {
    const c = heapC[1], i = heapI[1];
    heapC[1] = heapC[hn]; heapI[1] = heapI[hn]; hn--;
    let n = 1;
    for (;;) { let l = n << 1, r = l + 1, m = n; if (l <= hn && heapC[l] < heapC[m]) m = l; if (r <= hn && heapC[r] < heapC[m]) m = r; if (m === n) break; const tc = heapC[m]; heapC[m] = heapC[n]; heapC[n] = tc; const ti = heapI[m]; heapI[m] = heapI[n]; heapI[n] = ti; n = m; }
    if (c > field[i]) continue;
    const x = i % W, y = (i / W) | 0;
    for (let dy = -1; dy <= 1; dy++) {
      const ny = y + dy; if (ny < 0 || ny >= H) continue;
      for (let dx = -1; dx <= 1; dx++) {
        if (!dx && !dy) continue;
        const nx = x + dx; if (nx < 0 || nx >= W) continue;
        const ni = ny * W + nx, tc = tileCost[ni];
        if (!isFinite(tc)) continue;
        if (dx && dy && (!isFinite(tileCost[y * W + nx]) || !isFinite(tileCost[ny * W + x]))) continue;
        const nc = c + (dx && dy ? 1.4142 : 1) * tc;
        if (nc < field[ni]) { field[ni] = nc; push(nc, ni); }
      }
    }
  }
  return field;
}

// steer along the field gradient; returns [steer, throttle] or null when arrived
function followField(u, field, goalX, goalY, arriveTiles) {
  const dGoal = dist(u.x, u.y, goalX, goalY) / FP;
  if (dGoal <= arriveTiles) return null;
  const [tx, ty] = tileOf(u.x, u.y);
  let best = null, bestScore = Infinity;
  const cur = field[ty * map.width + tx];
  for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) {
    if (!dx && !dy) continue;
    const nx = tx + dx, ny = ty + dy;
    if (!passableTile(nx, ny)) continue;
    const v = field[ny * map.width + nx];
    if (!isFinite(v)) continue;
    const step = Math.hypot(dx, dy);
    // prefer tiles that reduce field cost fast and roughly face the goal
    const score = v + step * 0.35;
    if (score < bestScore) { bestScore = score; best = [nx, ny]; }
  }
  let want;
  if (best && (bestScore < cur + 1.5 || !isFinite(cur))) {
    want = angleTo(u.x, u.y, best[0] * FP + FP / 2, best[1] * FP + FP / 2);
  } else {
    want = angleTo(u.x, u.y, goalX, goalY);
  }
  const d = angDiff(u.heading, want);
  const spec = rules.units[u.kind];
  const steer = Math.max(-FP, Math.min(FP, Math.round(d / Math.max(spec.turnRate, 1) * FP)));
  const ad = Math.abs(d);
  const throttle = ad > 900 ? Math.round(FP * 0.15) : ad > 450 ? Math.round(FP * 0.55) : FP;
  return { steer, throttle, want };
}

function steerToward(u, gx, gy, throttleFrac) {
  const want = angleTo(u.x, u.y, gx, gy);
  const d = angDiff(u.heading, want);
  const spec = rules.units[u.kind];
  return {
    steer: Math.max(-FP, Math.min(FP, Math.round(d / Math.max(spec.turnRate, 1) * FP))),
    throttle: Math.round(FP * throttleFrac * (Math.abs(d) > 1000 ? 0.2 : 1)),
    want,
  };
}

// rough line-of-fire check: ruins/buildings block, thick forest stops shells
function laneClear(x0, y0, x1, y1) {
  const d = dist(x0, y0, x1, y1);
  const steps = Math.max(2, Math.floor(d / (FP * 0.5)));
  let forest = 0;
  for (let i = 2; i < steps - 1; i++) {
    const t = i / steps;
    const [tx, ty] = tileOf(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
    const c = terrainAt(tx, ty);
    if (c === 6 || c === 8) return false;
    if (c === 1) forest++;
  }
  return forest <= 7;
}
function friendlyInLane(u, tx, ty, units) {
  const dx = tx - u.x, dy = ty - u.y, len2 = dx * dx + dy * dy;
  if (!len2) return false;
  for (const f of units) {
    if (!f.alive || f.id === u.id || f.kind === "drone") continue;
    const t = ((f.x - u.x) * dx + (f.y - u.y) * dy) / len2;
    if (t <= 0.05 || t >= 0.95) continue;
    const px = u.x + dx * t, py = u.y + dy * t;
    if (dist(f.x, f.y, px, py) < FP * 1.6) return true;
  }
  return false;
}

globalThis.controller = {
  draft(h) {
    const d = h.draft;
    if (!d) return undefined;
    const cost = DRAFT.reduce((c, k) => c + (d.costs[k] ?? 99), 0);
    return cost <= d.budget && DRAFT.length >= d.min && DRAFT.length <= d.max &&
      DRAFT.every(k => d.roster.includes(k)) ? DRAFT.slice() : undefined;
  },

  hello(h) {
    rules = h.rules; map = h.map; side = h.side;
    objectives0 = h.objectives || [];
    buildTileCost();
    fields = objectives0.map(o => distanceField(o.x, o.y));
    const sp = map.spawns[side], es = map.spawns[1 - side];
    spawn = [sp[0] * FP + FP / 2, sp[1] * FP + FP / 2];
    enemySpawn = [es[0] * FP + FP / 2, es[1] * FP + FP / 2];
    memory = new Map(); unitState = new Map(); assignedObj = new Map();
    // assignment: heaviest objective gets APC + first MBT, next objectives get
    // the rest in weight order; scouts take flanks (or the heavy point last).
    const order = objectives0.map((o, i) => i).sort((a, b) => objectives0[b].weight - objectives0[a].weight);
    const units = (h.units || []).filter(u => u.alive);
    const byKind = k => units.filter(u => u.kind === k);
    const queue = [...byKind("apc"), ...byKind("mbt"), ...byKind("engineer"),
                   ...byKind("missile"), ...byKind("artillery"), ...byKind("scout"), ...byKind("drone")];
    queue.forEach((u, i) => {
      if (!order.length) return;
      // first two heavies stack the top point, everyone else spreads
      const idx = i < 2 ? order[0] : order[Math.min(i - 1, order.length - 1)];
      assignedObj.set(u.id, idx);
    });
  },

  tick(o) {
    const tick = o.tick;
    for (const c of o.contacts) memory.set(c.id, { ...c, last: tick });
    for (const [id, m] of memory) if (tick - m.last > 200) memory.delete(id);
    const visible = o.contacts;
    const alive = o.units.filter(u => u.alive);
    const orders = [];

    // shared focus: weakest visible enemy that at least one heavy can reach
    let focus = null, focusScore = Infinity;
    for (const c of visible) {
      const s = c.hpFrac / FP * 100 - (c.kind === "artillery" || c.kind === "missile" ? 18 : 0)
              - (c.kind === "drone" ? 25 : 0);
      if (s < focusScore) { focusScore = s; focus = c; }
    }

    for (const u of alive) {
      const spec = rules.units[u.kind];
      const order = { id: u.id };
      let st = unitState.get(u.id);
      if (!st) { st = { reverseUntil: 0, reverseDir: 1, mineDone: false, smokeAt: -999 }; unitState.set(u.id, st); }

      // nearest visible enemy + focus if in reach
      let near = null, nearD = Infinity;
      for (const c of visible) { const d = dist(u.x, u.y, c.x, c.y); if (d < nearD) { nearD = d; near = c; } }
      const gun = spec.gun || {};
      const range = gun.maxRange || 0;
      let target = near;
      if (focus && u.kind !== "drone") {
        const fd = dist(u.x, u.y, focus.x, focus.y);
        const canAA = gun.antiAir !== false;
        if (fd <= range * 1.05 && (focus.kind !== "drone" || canAA)) target = focus;
      }
      const targetD = target ? dist(u.x, u.y, target.x, target.y) : Infinity;

      // --- movement goal ---
      const objIdx = assignedObj.get(u.id) ?? 0;
      const obj = o.objectives[objIdx] || o.objectives[0];
      let goal = null, arrive = 1.2, useField = objIdx;
      if (obj) {
        goal = [obj.x, obj.y];
        arrive = Math.max(0.8, (obj.radius / FP) * 0.45);
        // if our point is safely held and another is empty/enemy, scouts and
        // the second heavy rotate; APC + first heavy stay.
        const mine = obj.owner === side && obj.state === "held";
        if (mine && (u.kind === "scout" || u.kind === "drone")) {
          let alt = -1, altW = -1;
          o.objectives.forEach((oo, i) => {
            if (i !== objIdx && !(oo.owner === side && oo.state === "held") && oo.weight > altW) { altW = oo.weight; alt = i; }
          });
          if (alt >= 0) { goal = [o.objectives[alt].x, o.objectives[alt].y]; useField = alt; }
        }
      } else goal = [map.width * FP / 2, map.height * FP / 2];

      // artillery/missile stand off behind their objective, toward spawn
      if ((u.kind === "artillery" || u.kind === "missile") && goal) {
        const back = u.kind === "artillery" ? 14 : 9;
        const a = Math.atan2(spawn[1] - goal[1], spawn[0] - goal[0]);
        goal = [goal[0] + Math.cos(a) * back * FP, goal[1] + Math.sin(a) * back * FP];
        useField = -1; arrive = 2;
      }
      // drone: hover over the enemy half / above contacts to spot
      if (u.kind === "drone") {
        goal = near ? [near.x, near.y] : [enemySpawn[0] * 0.35 + goal[0] * 0.65, enemySpawn[1] * 0.35 + goal[1] * 0.65];
        useField = -1; arrive = 6;
      }

      // combat positioning overrides the march
      let move = null, halt = false;
      const inFight = target && targetD <= range * 1.25 && u.kind !== "drone";
      if (inFight && gun.mode === "direct") {
        const ideal = u.kind === "mbt" ? range * 0.72 : range * 0.8;
        if (targetD > ideal * 1.25) move = steerToward(u, target.x, target.y, 1);
        else if (targetD < ideal * 0.45 && u.kind !== "apc") {
          // back off while keeping front armor to the threat
          const want = angleTo(u.x, u.y, target.x, target.y);
          const d = angDiff(u.heading, want);
          move = { steer: Math.max(-FP, Math.min(FP, Math.round(d / Math.max(spec.turnRate, 1) * FP))), throttle: -Math.round(FP * 0.6), want };
        } else if (u.kind === "scout") {
          // orbit: perpendicular point around the target
          const a = Math.atan2(u.y - target.y, u.x - target.x) + (u.id % 2 ? 0.55 : -0.55);
          move = steerToward(u, target.x + Math.cos(a) * ideal, target.y + Math.sin(a) * ideal, 0.85);
        } else {
          halt = true; // steady gun, front armor to target
          const want = angleTo(u.x, u.y, target.x, target.y);
          const d = angDiff(u.heading, want);
          if (Math.abs(d) > 140) move = { steer: Math.max(-FP, Math.min(FP, Math.round(d / Math.max(spec.turnRate, 1) * FP))), throttle: 0, want };
        }
      } else if (u.kind === "artillery" && near && nearD < FP * 13) {
        move = steerToward(u, spawn[0], spawn[1], 1); // run from anything close
      } else if (goal) {
        move = useField >= 0 && fields[useField]
          ? followField(u, fields[useField], goal[0], goal[1], arrive)
          : (dist(u.x, u.y, goal[0], goal[1]) / FP > arrive ? steerToward(u, goal[0], goal[1], 1) : null);
        if (!move) halt = true;
      }

      // dodge incoming artillery
      for (const inc of o.incoming || []) {
        if (inc.ticks <= 30 && dist(u.x, u.y, inc.x, inc.y) < FP * 4 && u.kind !== "drone") {
          const a = Math.atan2(u.y - inc.y, u.x - inc.x) + Math.PI / 2;
          move = steerToward(u, u.x + Math.cos(a) * FP * 8, u.y + Math.sin(a) * FP * 8, 1);
          halt = false;
        }
      }

      // blocked recovery
      if (u.blocked && tick >= st.reverseUntil && o.canMove) { st.reverseUntil = tick + 14; st.reverseDir = -st.reverseDir; }
      if (tick < st.reverseUntil && o.canMove) {
        order.throttle = -FP; order.steer = st.reverseDir * FP;
      } else if (move && o.canMove) {
        order.steer = move.steer; order.throttle = move.throttle;
      } else if (o.canMove) {
        order.throttle = 0;
        if (move) order.steer = move.steer;
      }

      // --- weapons ---
      if (target && u.kind !== "drone") {
        // lead the target
        const shellSpeed = gun.shellSpeed || FP * 2;
        const flight = gun.mode === "indirect"
          ? 40 + (targetD / FP) * 1.0
          : targetD / Math.max(shellSpeed, 1);
        const vx = Math.cos(target.heading / FULL * 2 * Math.PI) * (target.speed || 0);
        const vy = Math.sin(target.heading / FULL * 2 * Math.PI) * (target.speed || 0);
        const aimX = Math.round(target.x + vx * flight * 0.9);
        const aimY = Math.round(target.y + vy * flight * 0.9);

        if (gun.mode === "direct") {
          order.aimAt = [aimX, aimY];
          const aimed = Math.abs(angDiff(u.turret, angleTo(u.x, u.y, aimX, aimY))) <= (gun.aimTolerance || 100);
          const canAA = gun.antiAir !== false;
          if (u.reload === 0 && aimed && targetD <= range && targetD >= (gun.minRange || 0) &&
              (target.kind !== "drone" || canAA) &&
              laneClear(u.x, u.y, target.x, target.y) &&
              !friendlyInLane(u, target.x, target.y, alive)) {
            order.fire = [aimX, aimY];
          }
        } else if (gun.mode === "indirect") {
          if (u.reload === 0 && targetD >= gun.minRange && targetD <= gun.maxRange && u.ammo !== 0 &&
              !friendlyInLane(u, target.x, target.y, alive)) {
            // don't splash our own hulls near the aim point
            const ownNear = alive.some(f => f.id !== u.id && dist(f.x, f.y, aimX, aimY) < FP * 3.2);
            if (!ownNear) order.fire = [aimX, aimY];
          }
          order.aimAt = [aimX, aimY];
        } else if (gun.mode === "lockon" || u.kind === "missile") {
          order.target = target.id;
          order.aimAt = [target.x, target.y];
          if (u.reload === 0 && targetD >= (gun.minRange || 0) && targetD <= range && u.ammo !== 0 &&
              (u.lockTicks || 0) >= (gun.lockTicks || 40)) order.fire = true;
        }
        if (spec.secondary && u.reload2 === 0 && targetD <= spec.secondary.maxRange) order.fire = true;
      } else if (u.kind === "engineer" && near && nearD <= FP * 8) {
        order.aimAt = [near.x, near.y];
        if (u.reload2 === 0) order.fire = true;
      } else {
        // scan toward the enemy spawn while marching/holding
        order.aimAt = [Math.round(enemySpawn[0]), Math.round(enemySpawn[1])];
      }

      // engineer abilities
      if (u.kind === "engineer" && u.charges) {
        if (near && nearD < FP * 16 && u.hp < u.maxHp * 0.65 && u.charges.smoke > 0 && tick - st.smokeAt > 300) {
          order.ability = "smoke"; st.smokeAt = tick;
        } else if (!st.mineDone && obj && dist(u.x, u.y, obj.x, obj.y) < obj.radius && u.charges.mine > 0) {
          order.ability = "mine"; st.mineDone = true;
        }
      }
      orders.push(order);
    }
    return { units: orders };
  },
};
