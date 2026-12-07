//! Pure-Rust mathematical reflex kernels ported for `src\body_organs`.
//!
//! Provides deterministic latent equilibrium iteration, coupled belief-propagation decisions
//! with VM-11 falsification masking, 4-thread spectral orthogonalization, and DAG dampening.

#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]

use std::panic::catch_unwind;

pub const VIVY_SOUL_OK: i32 = 0;
pub const VIVY_SOUL_ERR_NULL_PTR: i32 = -1;
pub const VIVY_SOUL_ERR_INVALID_ARG: i32 = -2;
pub const VIVY_SOUL_ERR_PANIC: i32 = -99;

pub const LATENT_DIM: usize = 128;
pub const CTX_DIM: usize = 16;
pub const PERSONA_DIM: usize = 8;
pub const MAX_EQUILIBRIUM_STEPS: usize = 8;

#[inline]
fn clamp_f32(val: f32, lo: f32, hi: f32) -> f32 {
    if val.is_nan() || val.is_infinite() {
        return 0.5 * (lo + hi);
    }
    val.clamp(lo, hi)
}

#[inline]
fn layer_norm_128(x: &mut [f32; LATENT_DIM]) {
    let sum: f32 = x.iter().sum();
    let mean = sum / (LATENT_DIM as f32);
    let var_sum: f32 = x.iter().map(|&v| (v - mean) * (v - mean)).sum();
    let inv_std = 1.0_f32 / ((var_sum / (LATENT_DIM as f32)) + 1e-5_f32).sqrt();
    for v in x.iter_mut() {
        *v = (*v - mean) * inv_std;
    }
}

#[inline]
fn layer_norm_16(x: &mut [f32; 16]) {
    let sum: f32 = x.iter().sum();
    let mean = sum / 16.0;
    let var_sum: f32 = x.iter().map(|&v| (v - mean) * (v - mean)).sum();
    let inv_std = 1.0_f32 / ((var_sum / 16.0) + 1e-5_f32).sqrt();
    for v in x.iter_mut() {
        *v = (*v - mean) * inv_std;
    }
}

#[inline]
fn compute_epistemic_drive(
    ctx_16: &[f32; CTX_DIM],
    psi_8: &[f32; PERSONA_DIM],
    out_drive: &mut [f32; LATENT_DIM],
) {
    for j in 0..LATENT_DIM {
        let mut acc = 0.0_f32;
        for i in 0..CTX_DIM {
            let phase = ((i * 31 + j * 17 + 7) as f32) * 0.137_451_f32;
            let basis = phase.sin() * 0.25_f32;
            let scale = if i < 5 {
                2.4_f32
            } else if i >= 12 {
                0.10_f32
            } else {
                1.0_f32
            };
            acc += ctx_16[i] * basis * scale;
        }
        for p in 0..PERSONA_DIM {
            let phase_p = ((p * 23 + j * 13 + 3) as f32) * 0.193_11_f32;
            acc += psi_8[p] * phase_p.cos() * 0.12_f32;
        }
        out_drive[j] = acc;
    }
}

#[inline]
fn apply_contractive_eq(z: &[f32; LATENT_DIM], out: &mut [f32; LATENT_DIM]) {
    for j in 0..LATENT_DIM {
        let prev = z[(j + LATENT_DIM - 1) % LATENT_DIM];
        let curr = z[j];
        let next = z[(j + 1) % LATENT_DIM];
        let skip = z[(j + 7) % LATENT_DIM];
        out[j] = 0.48_f32 * curr + 0.16_f32 * prev + 0.16_f32 * next - 0.08_f32 * skip;
    }
}

/// Execute latent equilibrium loop over `ctx_16_ptr` and `persona_8_ptr`.
///
/// # Safety
/// All non-null pointer arguments must reference valid memory for their documented lengths.
pub unsafe fn vivy_soul_run_equilibrium_loop(
    ctx_16_ptr: *const f32,
    persona_8_ptr: *const f32,
    max_steps: u32,
    out_final_latent_16: *mut f32,
    out_step_energies_8: *mut f32,
    out_total_steps: *mut u32,
    out_backtrack_count: *mut u32,
    out_final_vm11_weight: *mut f32,
    out_reality_alignment: *mut f32,
) -> i32 {
    catch_unwind(|| {
        if ctx_16_ptr.is_null()
            || persona_8_ptr.is_null()
            || out_final_latent_16.is_null()
            || out_step_energies_8.is_null()
            || out_total_steps.is_null()
            || out_backtrack_count.is_null()
            || out_final_vm11_weight.is_null()
            || out_reality_alignment.is_null()
        {
            return VIVY_SOUL_ERR_NULL_PTR;
        }

        let ctx_slice = std::slice::from_raw_parts(ctx_16_ptr, CTX_DIM);
        let psi_slice = std::slice::from_raw_parts(persona_8_ptr, PERSONA_DIM);
        let mut ctx_16 = [0.0_f32; CTX_DIM];
        let mut psi_8 = [0.0_f32; PERSONA_DIM];
        for i in 0..CTX_DIM {
            ctx_16[i] = clamp_f32(ctx_slice[i], -10.0, 10.0);
        }
        for i in 0..PERSONA_DIM {
            psi_8[i] = clamp_f32(psi_slice[i], 0.0, 1.0);
        }

        let steps_limit = (max_steps as usize).clamp(1, MAX_EQUILIBRIUM_STEPS);
        let mut drive = [0.0_f32; LATENT_DIM];
        compute_epistemic_drive(&ctx_16, &psi_8, &mut drive);

        let mut z = drive;
        layer_norm_128(&mut z);
        let mut best_z = z;

        let subtext_score = ctx_16[2];
        let contradiction_flag = ctx_16[4] > 0.0;

        let mut contradiction_energy = if contradiction_flag {
            0.78_f32
        } else if subtext_score >= 0.50 {
            0.62_f32
        } else {
            0.22_f32
        };

        let mut backtrack_count = 0u32;
        let mut vm11_weight = 1.0_f32;
        let mut executed_steps = 0u32;
        let step_energies = std::slice::from_raw_parts_mut(out_step_energies_8, MAX_EQUILIBRIUM_STEPS);
        step_energies.fill(0.0);

        for k in 0..steps_limit {
            executed_steps += 1;
            let mut eq_z = [0.0_f32; LATENT_DIM];
            apply_contractive_eq(&z, &mut eq_z);

            let mut z_cand = [0.0_f32; LATENT_DIM];
            for j in 0..LATENT_DIM {
                z_cand[j] = 0.60_f32 * eq_z[j] + 0.40_f32 * drive[j];
            }
            layer_norm_128(&mut z_cand);

            if k == 0 && (contradiction_flag || subtext_score >= 0.50) {
                backtrack_count += 1;
                vm11_weight *= 0.5_f32;

                let mut corr_ctx = [0.0_f32; CTX_DIM];
                corr_ctx[2] = -subtext_score;
                corr_ctx[4] = -1.0_f32;
                let zero_psi = [0.0_f32; PERSONA_DIM];
                let mut corr_drive = [0.0_f32; LATENT_DIM];
                compute_epistemic_drive(&corr_ctx, &zero_psi, &mut corr_drive);

                for j in 0..LATENT_DIM {
                    drive[j] += 0.85_f32 * corr_drive[j];
                    z[j] = 0.50_f32 * best_z[j] + 0.50_f32 * drive[j];
                }
                layer_norm_128(&mut z);
                contradiction_energy *= 0.42_f32;
                step_energies[k] = contradiction_energy;
            } else {
                let mut diff_sq = 0.0_f32;
                for j in 0..LATENT_DIM {
                    let d = z_cand[j] - z[j];
                    diff_sq += d * d;
                }
                let delta_norm = diff_sq.sqrt();
                z = z_cand;
                best_z = z;
                contradiction_energy = (contradiction_energy * 0.50_f32 - 0.03_f32).max(0.01_f32);
                step_energies[k] = contradiction_energy;

                if contradiction_energy < 0.06_f32 && delta_norm < 0.12_f32 && k >= 2 {
                    break;
                }
            }
        }

        let out_lat = std::slice::from_raw_parts_mut(out_final_latent_16, CTX_DIM);
        out_lat[..CTX_DIM].copy_from_slice(&z[..CTX_DIM]);

        *out_total_steps = executed_steps;
        *out_backtrack_count = backtrack_count;
        *out_final_vm11_weight = vm11_weight;
        *out_reality_alignment = (1.0_f32 - contradiction_energy).clamp(0.0, 1.0);
        VIVY_SOUL_OK
    })
    .unwrap_or(VIVY_SOUL_ERR_PANIC)
}

/// Coupled max-product belief propagation decision with VM-11 falsification mask.
///
/// # Safety
/// All non-null pointer arguments must reference valid memory matching `num_vars` and `states_per_var`.
pub unsafe fn vivy_nps_coupled_decide(
    num_vars: u32,
    states_per_var: u32,
    base_unary_ptr: *const f32,
    driver_shifts_ptr: *const f32,
    falsified_unary_mask_ptr: *const u8,
    pairwise_coupling_ptr: *const f32,
    out_chosen_states_ptr: *mut u32,
    out_belief_scores_ptr: *mut f32,
    out_total_coupled_score: *mut f32,
    out_falsification_violations: *mut u32,
) -> i32 {
    catch_unwind(|| {
        if base_unary_ptr.is_null()
            || driver_shifts_ptr.is_null()
            || falsified_unary_mask_ptr.is_null()
            || pairwise_coupling_ptr.is_null()
            || out_chosen_states_ptr.is_null()
            || out_belief_scores_ptr.is_null()
            || out_total_coupled_score.is_null()
            || out_falsification_violations.is_null()
        {
            return VIVY_SOUL_ERR_NULL_PTR;
        }
        let k_vars = num_vars as usize;
        let s_cnt = states_per_var as usize;
        if k_vars == 0 || k_vars > 8 || s_cnt == 0 || s_cnt > 8 {
            return VIVY_SOUL_ERR_INVALID_ARG;
        }

        let unary_len = k_vars * s_cnt;
        let pair_len = k_vars * k_vars * s_cnt * s_cnt;
        let base_u = std::slice::from_raw_parts(base_unary_ptr, unary_len);
        let shifts = std::slice::from_raw_parts(driver_shifts_ptr, unary_len);
        let fals_mask = std::slice::from_raw_parts(falsified_unary_mask_ptr, unary_len);
        let pair_mat = std::slice::from_raw_parts(pairwise_coupling_ptr, pair_len);

        const FALS_PENALTY: f64 = -10.0;
        const DAMPING: f64 = 0.50;

        let mut unary = [[0.0_f64; 8]; 8];
        for u in 0..k_vars {
            for s in 0..s_cnt {
                let idx = u * s_cnt + s;
                let mut val = (base_u[idx] as f64).clamp(0.05, 0.99) + (shifts[idx] as f64);
                if fals_mask[idx] != 0 {
                    val += FALS_PENALTY;
                }
                unary[u][s] = val;
            }
        }

        let mut beliefs = unary;
        let passes = 2.max(k_vars.saturating_sub(1));
        for _ in 0..passes {
            let mut next_b = unary;
            for u in 0..k_vars {
                for v in (u + 1)..k_vars {
                    let mut msg_v_to_u = [f64::NEG_INFINITY; 8];
                    let mut msg_u_to_v = [f64::NEG_INFINITY; 8];
                    for su in 0..s_cnt {
                        for sv in 0..s_cnt {
                            let p_idx = ((u * k_vars + v) * s_cnt + su) * s_cnt + sv;
                            let coup = pair_mat[p_idx] as f64;
                            let v2u = coup + beliefs[v][sv];
                            if v2u > msg_v_to_u[su] {
                                msg_v_to_u[su] = v2u;
                            }
                            let u2v = coup + beliefs[u][su];
                            if u2v > msg_u_to_v[sv] {
                                msg_u_to_v[sv] = u2v;
                            }
                        }
                    }
                    for su in 0..s_cnt {
                        next_b[u][su] += DAMPING * msg_v_to_u[su];
                    }
                    for sv in 0..s_cnt {
                        next_b[v][sv] += DAMPING * msg_u_to_v[sv];
                    }
                }
            }
            beliefs = next_b;
        }

        let mut chosen = [0usize; 8];
        let mut violations = 0u32;
        for u in 0..k_vars {
            let mut best_s = 0usize;
            for s in 1..s_cnt {
                if beliefs[u][s] > beliefs[u][best_s] {
                    best_s = s;
                }
            }
            if fals_mask[u * s_cnt + best_s] != 0 {
                let mut found_valid = None;
                let mut best_valid_val = f64::NEG_INFINITY;
                for s in 0..s_cnt {
                    if fals_mask[u * s_cnt + s] == 0 && beliefs[u][s] > best_valid_val {
                        best_valid_val = beliefs[u][s];
                        found_valid = Some(s);
                    }
                }
                if let Some(vs) = found_valid {
                    best_s = vs;
                } else {
                    violations += 1;
                }
            }
            chosen[u] = best_s;
        }

        let mut mean_prior = 0.0_f64;
        let mut pair_sum = 0.0_f64;
        for u in 0..k_vars {
            mean_prior += (base_u[u * s_cnt + chosen[u]] as f64).clamp(0.05, 0.99);
            for v in (u + 1)..k_vars {
                let p_idx = ((u * k_vars + v) * s_cnt + chosen[u]) * s_cnt + chosen[v];
                pair_sum += pair_mat[p_idx] as f64;
            }
        }
        mean_prior /= k_vars as f64;
        let pair_harmony = (pair_sum.max(0.0) / (k_vars as f64)).tanh();
        let total_score = if violations > 0 {
            0.0_f32
        } else {
            (0.72 * mean_prior + 0.28 * pair_harmony).clamp(0.0, 0.995) as f32
        };

        let out_states = std::slice::from_raw_parts_mut(out_chosen_states_ptr, k_vars);
        let out_beliefs = std::slice::from_raw_parts_mut(out_belief_scores_ptr, k_vars);
        for u in 0..k_vars {
            out_states[u] = chosen[u] as u32;
            out_beliefs[u] = beliefs[u][chosen[u]] as f32;
        }
        *out_total_coupled_score = total_score;
        *out_falsification_violations = violations;
        VIVY_SOUL_OK
    })
    .unwrap_or(VIVY_SOUL_ERR_PANIC)
}

/// Topological sort and monotone VM-11 dampening step on a thought DAG.
///
/// # Safety
/// All non-null pointers must reference valid arrays matching `num_nodes`.
pub unsafe fn vivy_nps_thought_graph_step(
    num_nodes: u32,
    adj_matrix_ptr: *const u8,
    node_conf_ptr: *const f32,
    falsified_counts_ptr: *const u32,
    out_has_cycle: *mut u32,
    out_topo_order_ptr: *mut u32,
    out_topo_len: *mut u32,
    out_dampened_weights_ptr: *mut f32,
) -> i32 {
    catch_unwind(|| {
        if adj_matrix_ptr.is_null()
            || node_conf_ptr.is_null()
            || falsified_counts_ptr.is_null()
            || out_has_cycle.is_null()
            || out_topo_order_ptr.is_null()
            || out_topo_len.is_null()
            || out_dampened_weights_ptr.is_null()
        {
            return VIVY_SOUL_ERR_NULL_PTR;
        }
        let n = num_nodes as usize;
        if n == 0 || n > 32 {
            return VIVY_SOUL_ERR_INVALID_ARG;
        }
        let adj = std::slice::from_raw_parts(adj_matrix_ptr, n * n);
        let conf = std::slice::from_raw_parts(node_conf_ptr, n);
        let fals = std::slice::from_raw_parts(falsified_counts_ptr, n);
        let out_topo = std::slice::from_raw_parts_mut(out_topo_order_ptr, n);
        let out_w = std::slice::from_raw_parts_mut(out_dampened_weights_ptr, n);

        for i in 0..n {
            let c = clamp_f32(conf[i], 0.0, 1.0);
            let f_cnt = fals[i].min(64) as i32;
            out_w[i] = c * 0.5_f32.powi(f_cnt);
        }

        let mut in_deg = [0u32; 32];
        for src in 0..n {
            for dst in 0..n {
                if adj[src * n + dst] != 0 {
                    in_deg[dst] += 1;
                }
            }
        }
        let mut visited = [false; 32];
        let mut t_len = 0usize;
        loop {
            let mut next_node = None;
            for i in 0..n {
                if !visited[i] && in_deg[i] == 0 {
                    next_node = Some(i);
                    break;
                }
            }
            if let Some(u) = next_node {
                visited[u] = true;
                out_topo[t_len] = u as u32;
                t_len += 1;
                for dst in 0..n {
                    if adj[u * n + dst] != 0 && in_deg[dst] > 0 {
                        in_deg[dst] -= 1;
                    }
                }
            } else {
                break;
            }
        }

        *out_topo_len = t_len as u32;
        *out_has_cycle = u32::from(t_len < n);
        VIVY_SOUL_OK
    })
    .unwrap_or(VIVY_SOUL_ERR_PANIC)
}

/// Orthogonal N-thread speculative cognitive core reflex kernel.
///
/// # Safety
/// All non-null pointer arguments must reference valid slices matching `n_threads`.
pub unsafe fn vivy_core_500m_n_thread_think(
    ctx_16_ptr: *const f32,
    persona_8_ptr: *const f32,
    n_threads: u32,
    max_steps: u32,
    out_stream_latents_ptr: *mut f32,
    out_stream_scores_ptr: *mut f32,
    out_winning_thread: *mut u32,
    out_spectral_orthogonality: *mut f32,
    out_command_vector_16_ptr: *mut f32,
) -> i32 {
    catch_unwind(|| {
        if ctx_16_ptr.is_null()
            || persona_8_ptr.is_null()
            || out_stream_latents_ptr.is_null()
            || out_stream_scores_ptr.is_null()
            || out_winning_thread.is_null()
            || out_spectral_orthogonality.is_null()
            || out_command_vector_16_ptr.is_null()
        {
            return VIVY_SOUL_ERR_NULL_PTR;
        }
        let n_t = (n_threads as usize).clamp(2, 8);
        let steps_cap = (max_steps as usize).clamp(2, 8);
        let ctx = std::slice::from_raw_parts(ctx_16_ptr, 16);
        let psi = std::slice::from_raw_parts(persona_8_ptr, 8);

        let mut streams = [[0.0_f32; 16]; 8];
        for t in 0..n_t {
            let phase_shift = (t as f32) * std::f32::consts::FRAC_PI_4;
            for i in 0..16 {
                let role_bias = match t % 4 {
                    0 => if i < 5 { 1.45 } else { 0.85 },
                    1 => if (4..12).contains(&i) { 1.50 } else { 0.90 },
                    2 => if i <= 3 || (6..=10).contains(&i) { 1.55 } else { 0.80 },
                    _ => if i == 2 || i == 4 { -1.65 } else { 1.15 * (phase_shift + i as f32).cos() },
                };
                streams[t][i] = ctx[i] * role_bias + psi[i % 8] * (0.35 + 0.08 * ((i + t) as f32).sin());
            }
            layer_norm_16(&mut streams[t]);
        }

        let mut stream_vm11 = [1.0_f32; 8];
        for step in 0..steps_cap {
            for t in 0..n_t {
                let mut next_z = [0.0_f32; 16];
                for i in 0..16 {
                    let prev = streams[t][(i + 15) % 16];
                    let curr = streams[t][i];
                    let next = streams[t][(i + 1) % 16];
                    let eq_mix = 0.54 * curr + 0.23 * prev - 0.19 * next;
                    next_z[i] = 0.64 * eq_mix + 0.36 * ctx[i];
                }
                if step == 0 && (t % 4 == 3) && (ctx[4] > 0.0 || ctx[2] >= 0.45) {
                    next_z[2] = -ctx[2] * 1.4;
                    next_z[4] = -1.35;
                } else if step == 0 && (t % 4 == 0) && (ctx[4] > 0.0) {
                    stream_vm11[t] *= 0.5;
                }
                layer_norm_16(&mut next_z);
                streams[t] = next_z;
            }

            for t in 1..n_t {
                for p in 0..t {
                    let mut dot = 0.0_f32;
                    let mut norm_p = 0.0_f32;
                    for i in 0..16 {
                        dot += streams[t][i] * streams[p][i];
                        norm_p += streams[p][i] * streams[p][i];
                    }
                    let proj = dot / (norm_p + 1e-6);
                    for i in 0..16 {
                        streams[t][i] -= 0.35 * proj * streams[p][i];
                    }
                }
                layer_norm_16(&mut streams[t]);
            }
        }

        let mut cos_sum = 0.0_f32;
        let mut pair_cnt = 0u32;
        for a in 0..n_t {
            for b in (a + 1)..n_t {
                let mut dot = 0.0_f32;
                let mut na = 0.0_f32;
                let mut nb = 0.0_f32;
                for i in 0..16 {
                    dot += streams[a][i] * streams[b][i];
                    na += streams[a][i] * streams[a][i];
                    nb += streams[b][i] * streams[b][i];
                }
                let cos_ab = (dot / ((na * nb).sqrt() + 1e-6)).abs();
                cos_sum += cos_ab;
                pair_cnt += 1;
            }
        }
        let orthogonality = clamp_f32(1.0 - (cos_sum / (pair_cnt.max(1) as f32)), 0.0, 1.0);

        let out_latents = std::slice::from_raw_parts_mut(out_stream_latents_ptr, n_t * 16);
        let out_scores = std::slice::from_raw_parts_mut(out_stream_scores_ptr, n_t);
        let out_cmd = std::slice::from_raw_parts_mut(out_command_vector_16_ptr, 16);

        let mut best_t = 0usize;
        let mut best_score = f32::NEG_INFINITY;
        let mut score_sum = 0.0_f32;

        for t in 0..n_t {
            let role_bonus = match t % 4 {
                3 if ctx[4] > 0.0 => 0.38,
                2 if ctx[2] >= 0.45 => 0.36,
                1 if ctx[5] >= 0.25 && ctx[4] <= 0.0 => 0.34,
                0 => 0.22,
                _ => 0.15,
            };
            let sc = clamp_f32((0.62 + role_bonus) * stream_vm11[t], 0.05, 0.995);
            out_scores[t] = sc;
            score_sum += sc;
            if sc > best_score {
                best_score = sc;
                best_t = t;
            }
            out_latents[t * 16..(t + 1) * 16].copy_from_slice(&streams[t]);
        }

        for i in 0..16 {
            let mut fused = 0.0_f32;
            for t in 0..n_t {
                fused += (out_scores[t] / score_sum.max(1e-6)) * streams[t][i];
            }
            out_cmd[i] = fused;
        }
        if let Ok(arr) = <&mut [f32; 16]>::try_from(out_cmd) {
            layer_norm_16(arr);
        }

        *out_winning_thread = best_t as u32;
        *out_spectral_orthogonality = orthogonality;
        VIVY_SOUL_OK
    })
    .unwrap_or(VIVY_SOUL_ERR_PANIC)
}
