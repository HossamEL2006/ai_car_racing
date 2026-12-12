use crate::{
    VSYNC_ENABLED,
    default_game_config::{ENGINE_ACCELERATION, FRICTION_FACTOR, THEORETICAL_MAX_SPEED},
    game::{Game, GameConfig, Player, PlayerDecision},
    screen_graphic::TextFont,
    texture_cache::{HashableGraphicProps, TextureCache},
    world_objects::{Camera, WorldCoords, WorldPolygon, WorldVector},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ndarray::Array2;
use ndarray_rand::{RandomExt, rand_distr::StandardNormal};
use sdl3::{
    event::Event,
    keyboard::Keycode::{self},
    pixels::Color,
    ttf,
    video::Window,
};
use std::fs::OpenOptions;
use std::io::Write;
use std::time::{self, Duration};

const NN_ARCHITECTURE: [usize; 4] = [20, 20, 20, 5];
const SCREEN_WIDTH: u32 = 1600;
const SCREEN_HEIGHT: u32 = 900;
const N_PLAYERS: usize = 1000;
const FST_PLACE_COLOR: Color = Color::RGB(213, 176, 17);
const SND_PLACE_COLOR: Color = Color::RGB(183, 192, 191);
const THR_PLACE_COLOR: Color = Color::RGB(126, 89, 32);
const LATEST_GEN_WINNERS_COLOR: Color = Color::RGB(0, 255, 0);
const OTHER_GEN_WINNERS_COLOR: Color = Color::RGB(0, 0, 255);
const WINNER_HISTORY_GENERATIONS: usize = 3;
const TICK_EXTENSION_PER_GENERATION: usize = 30;

struct TrainingProcess {
    game_config: GameConfig,
    game: Game,
    nns: Vec<NeuralNetwork>,
    game_ticks_per_generation: usize,
    generation: usize,
    winners_history_generations: usize,
    winners_history: Vec<Vec<NeuralNetwork>>,
    log_file_path: Option<String>,
}

impl TrainingProcess {
    fn new(n_players: usize, game_config: GameConfig) -> Self {
        let game = Game::init_game(n_players, game_config.clone());
        let nns = (0..n_players)
            .map(|_| NeuralNetwork::random_normal(&NN_ARCHITECTURE))
            .collect::<Vec<_>>();
        Self {
            game,
            game_config,
            nns,
            game_ticks_per_generation: 60 * 5,
            generation: 0,
            winners_history_generations: WINNER_HISTORY_GENERATIONS,
            winners_history: Vec::new(),
            log_file_path: None,
        }
    }

    fn continue_from_log(n_players: usize, game_config: GameConfig, log_file_path: &str) -> Self {
        // Set the nns to be the winners from the last self.winners_history_generations generations
        // in the log file
        // loop the file in reverse and read the last self.winners_history_generations generations
        let mut winners_history: Vec<Vec<NeuralNetwork>> = vec![Vec::new()];
        let mut rev_generation = 0;
        let mut next_generation = None;
        for line in std::fs::read_to_string(log_file_path)
            .unwrap()
            .lines()
            .rev()
        {
            if line.starts_with("Generation") {
                rev_generation += 1;
                if rev_generation >= WINNER_HISTORY_GENERATIONS {
                    break;
                }
                winners_history.push(Vec::new());
                if next_generation.is_none() {
                    next_generation = Some(
                        line.split_whitespace()
                            .nth(1)
                            .unwrap()
                            .parse::<usize>()
                            .unwrap()
                            + 1,
                    );
                }
            } else if !line.trim().is_empty() {
                let nn = NeuralNetwork::from_ascii(line);
                winners_history.last_mut().unwrap().push(nn);
            }
        }

        let game = Game::init_game(n_players, game_config.clone());

        let mut nns = winners_history
            .iter()
            .flat_map(|winners| winners.clone())
            .collect::<Vec<_>>();

        if n_players < nns.len() {
            panic!(
                "Number of players ({}) is less than the number of winners in the log file ({})",
                n_players,
                nns.len()
            );
        }
        // TODO: Make it so that n_players is loaded from the log file to avoid the entire OS
        // crashing if n_players - nns.len() overflows usize (in release mode)
        let nns_to_add = n_players - nns.len();
        for _ in 0..nns_to_add {
            nns.push(NeuralNetwork::random_normal(&NN_ARCHITECTURE));
        } // TODO: Replace by a call to a function that automatically generates remainins NNs

        Self {
            game,
            game_config,
            nns,
            game_ticks_per_generation: 60 * 5
                + TICK_EXTENSION_PER_GENERATION * next_generation.unwrap_or(0),
            generation: next_generation.unwrap_or(0),
            winners_history_generations: WINNER_HISTORY_GENERATIONS,
            winners_history,
            log_file_path: Some(log_file_path.to_string()),
        }
    }

    fn set_log_file_path(&mut self, path: &str) {
        self.log_file_path = Some(path.to_string());
    }

    fn init_new_game(&mut self) {
        self.game = Game::init_game(N_PLAYERS, self.game_config.clone());
    }

    fn set_game_ticks_per_generation(&mut self, ticks: usize) {
        self.game_ticks_per_generation = ticks;
    }

    fn get_player_input_vector(game: &Game, player_idx: usize) -> Array2<f32> {
        let player = &game.players()[player_idx];
        let mut input = Array2::<f32>::zeros((1, NN_ARCHITECTURE[0]));

        input[[0, 0]] = THEORETICAL_MAX_SPEED.recip() * player.car().velocity().norm().value();

        let car_acc = player.car().acceleration();
        let car_dir = player.car().direction().normalized();
        let acc_relative_x = car_acc.dot(&car_dir);
        let car_orthogonal_dir = car_dir.orthogonal();
        let acc_relative_y = car_acc.dot(&car_orthogonal_dir);
        input[[0, 1]] = acc_relative_x.value() / ENGINE_ACCELERATION;
        input[[0, 2]] = acc_relative_y.value() / ENGINE_ACCELERATION;
        input[[0, 3]] = player.car().curr_friction_factor() / (6. * FRICTION_FACTOR);

        let n_angles = 10;

        for i in 0..n_angles {
            let angle = 2.0 * std::f32::consts::PI * (i as f32) / (n_angles as f32);
            let car_dir = player.car().direction();
            let ray_dir = car_dir.rotated(angle);

            let intersection = get_first_intersection(
                &player.car().coords(),
                &ray_dir,
                &[game.track().inner_border(), game.track().outer_border()],
            );
            let distance = intersection.map(|intersection_point| {
                let vec = intersection_point - player.car().coords();
                // debug_vectors[id]
                //     .push(vec.as_graphic(player.car().coords(), Color::RGB(200, 0, 0)));
                vec.norm().value()
            });
            input[[0, 4 + i]] = distance.map(|x| x / 60.).unwrap_or(10.);
        }

        // include the next couple of checkpoints (relative angle and distance) in the input vector
        let player = &game.players()[player_idx];
        let path = &game.track().bezier_path().coords;
        let base = game.player_progressions()[player_idx].last_checkpoint_idx();
        for i in 0..3 {
            let middle_checkpoint = path[(base + 1 + i * 5) % path.len()];
            let checkpoint_vec = middle_checkpoint - player.car().coords();
            let relative_angle = checkpoint_vec.angle_to(&player.car().direction());
            let distance = checkpoint_vec.norm().value();
            input[[0, 4 + n_angles + i * 2]] = relative_angle / std::f32::consts::PI;
            input[[0, 4 + n_angles + i * 2 + 1]] = distance / 60.;
        }

        input
    }

    fn get_player_decision_from_nn_output(
        player: &Player,
        nn_output: &Array2<f32>,
    ) -> PlayerDecision {
        let accelerate = nn_output[[0, 0]] > 0.5;
        let pos_x_acceleration = nn_output[[0, 1]];
        let neg_x_acceleration = nn_output[[0, 2]];
        let pos_y_acceleration = nn_output[[0, 3]];
        let neg_y_acceleration = nn_output[[0, 4]];
        let x_acceleration = pos_x_acceleration - neg_x_acceleration;
        let y_acceleration = pos_y_acceleration - neg_y_acceleration;

        let car_dir = player.car().direction().normalized();
        let car_orthogonal_dir = car_dir.orthogonal();

        PlayerDecision {
            direction: x_acceleration * car_dir + y_acceleration * car_orthogonal_dir,
            accelerate,
        }
    }

    fn get_player_decisions(&self) -> [PlayerDecision; N_PLAYERS] {
        let mut player_decisions: [PlayerDecision; N_PLAYERS] = [PlayerDecision {
            direction: WorldVector::zero(),
            accelerate: false,
        }; N_PLAYERS];

        for (id, player) in self.game.players().iter().enumerate() {
            let input = TrainingProcess::get_player_input_vector(&self.game, id);
            let output = self.nns[id].forward(&input);
            player_decisions[id] =
                TrainingProcess::get_player_decision_from_nn_output(player, &output);
        }

        player_decisions
    }

    fn run_generation_tick(&mut self) {
        // runs a single iteration (game tick) of the current generation
        let player_decisions = self.get_player_decisions();
        for (id, player) in self.game.mut_players().iter_mut().enumerate() {
            player.make_decision(player_decisions[id]);
        }
        self.game.update();
    }

    fn run_generation(&mut self) {
        println!(
            "Running generation {}. Ticks: {} game ticks.",
            self.generation,
            self.game_ticks_per_generation - self.game.game_tick() as usize
        );
        for _ in 0..(self.game_ticks_per_generation - self.game.game_tick() as usize) {
            self.run_training_iteration();
        }
    }

    fn run_training_iteration(&mut self) {
        self.run_generation_tick();
        if self.game.game_tick() == self.game_ticks_per_generation as u32 {
            let best_score = self
                .game
                .player_progressions()
                .iter()
                .map(|progression| progression.last_checkpoint_idx())
                .max()
                .unwrap_or(0);
            let best_nn = self
                .game
                .player_progressions()
                .iter()
                .enumerate()
                .max_by_key(|(_, progression)| progression.last_checkpoint_idx())
                .map(|(id, _)| &self.nns[id])
                .unwrap();
            println!(
                "Generation {} completed. Best score: {}, performed by:\n{}",
                self.generation,
                best_score,
                best_nn.as_ascii()
            );
            self.init_new_generation();
        }
    }

    fn select_best_nns(&self, n_to_select: usize) -> Vec<NeuralNetwork> {
        let mut nn_scores: Vec<(usize, f32)> = self
            .game
            .player_progressions()
            .iter()
            .enumerate()
            .map(|(id, progression)| (id, progression.last_checkpoint_idx() as f32))
            .collect();

        nn_scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());

        nn_scores
            .iter()
            .take(n_to_select)
            .map(|(id, _)| self.nns[*id].clone())
            .collect()
    }

    fn init_new_generation(&mut self) {
        // Initialize a new generation of neural networks
        let n_to_select = N_PLAYERS / 15;
        let best_nns = self.select_best_nns(n_to_select);
        self.nns = best_nns.clone();
        let old_winners: Vec<NeuralNetwork> = self
            .winners_history
            .iter()
            .flat_map(|winners| winners.clone())
            .collect();
        let n_old_winners = old_winners.len();
        self.nns.extend(old_winners);
        let n_nns_to_add = N_PLAYERS - self.nns.len();
        let nns_to_add: Vec<NeuralNetwork> = (0..n_nns_to_add)
            .map(|idx| {
                let parent_nn = &self.nns[idx % self.nns.len()];
                let mut new_nn = parent_nn.clone();
                new_nn.mutate(0.1);
                new_nn
            })
            .collect();
        self.nns.extend(nns_to_add);

        // Initialize a new game for the next generation
        self.init_new_game();
        for i in 0..self.nns.len() {
            let color: Option<Color> = if i == 0 {
                Some(FST_PLACE_COLOR)
            } else if i == 1 {
                Some(SND_PLACE_COLOR)
            } else if i == 2 {
                Some(THR_PLACE_COLOR)
            } else if i < n_to_select {
                Some(LATEST_GEN_WINNERS_COLOR)
            } else if i < n_to_select + n_old_winners {
                Some(OTHER_GEN_WINNERS_COLOR)
            } else {
                None
            };
            if let Some(color) = color {
                self.game.mut_players()[i].mut_car().set_color(color);
            }
        }
        self.set_game_ticks_per_generation(
            self.game_ticks_per_generation + TICK_EXTENSION_PER_GENERATION,
        );
        self.generation += 1;

        println!(
            "Generation {} initialized ({} game ticks).",
            self.generation, self.game_ticks_per_generation
        );

        // log into the file
        if let Some(log_file_path) = &self.log_file_path {
            // winners of the generation ordered by score (best first) are logged in the file
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_file_path)
                .unwrap();
            // write on each line the ascii representation of best_nns
            writeln!(file, "Generation {} winners:", self.generation - 1).unwrap();
            best_nns.iter().for_each(|nn| {
                writeln!(file, "{}", nn.as_ascii()).unwrap();
            });
        }

        // Update winners history
        self.winners_history.push(best_nns);
        if self.winners_history.len() > self.winners_history_generations {
            self.winners_history.remove(0);
        }
    }
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

#[derive(Clone)]
pub struct NeuralNetwork {
    weights: Vec<Array2<f32>>,
    biases: Vec<Array2<f32>>,
}

impl NeuralNetwork {
    fn random_normal(architecture: &[usize]) -> Self {
        let weights = architecture
            .windows(2)
            .map(|w| Array2::<f32>::random((w[0], w[1]), StandardNormal))
            .collect::<Vec<_>>();
        let biases = architecture
            .windows(2)
            .map(|w| Array2::<f32>::random((1, w[1]), StandardNormal))
            .collect::<Vec<_>>();
        Self { weights, biases }
    }

    fn forward(&self, input: &Array2<f32>) -> Array2<f32> {
        let mut output = input.clone();
        for (layer, bias) in self.weights.iter().zip(&self.biases) {
            output = output.dot(layer);
            output += bias; // (1, n_out) bias is broadcast over the rows
            output.mapv_inplace(sigmoid);
        }
        output
    }

    fn mutate(&mut self, mutation_rate: f32) {
        let mutate_value = |x: f32| {
            if rand::random::<f32>() < mutation_rate {
                x + rand::random::<f32>() * 2.0 - 1.0 // Add a random value between -1 and 1
            } else {
                x
            }
        };
        for layer in &mut self.weights {
            layer.mapv_inplace(mutate_value);
        }
        for bias in &mut self.biases {
            bias.mapv_inplace(mutate_value);
        }
    }

    fn as_ascii(&self) -> String {
        let mut ascii_representation = String::new();

        // extract the architecture of the neural network
        let mut architecture: Vec<String> = self
            .weights
            .iter()
            .map(|layer| layer.shape()[0].to_string())
            .collect();
        if let Some(last) = self.weights.last() {
            architecture.push(last.shape()[1].to_string());
        }
        ascii_representation.push_str(&architecture.join(":"));

        // extract a vector of bytes of each layer (weights first, then biases)
        let bytes = self
            .weights
            .iter()
            .zip(&self.biases)
            .flat_map(|(layer, bias)| {
                layer
                    .iter()
                    .chain(bias.iter())
                    .flat_map(|&value| value.to_le_bytes())
            })
            .collect::<Vec<u8>>();

        // convert the bytes to a base64 string
        let base64_string: String = STANDARD.encode(&bytes);
        ascii_representation.push_str(&format!(":{}", base64_string));

        ascii_representation
    }

    fn from_ascii(ascii: &str) -> Self {
        // Strings starting with "#nobias" only contain weights: all biases are set to 0.
        let (has_biases, ascii) = match ascii.strip_prefix("#nobias") {
            Some(rest) => (false, rest.trim_start_matches(':')),
            None => (true, ascii),
        };

        let parts: Vec<&str> = ascii.split(':').collect();
        let architecture: Vec<usize> = parts[0..parts.len() - 1]
            .iter()
            .map(|&s| s.parse::<usize>().unwrap())
            .collect();
        let base64_string = parts.last().unwrap();
        let bytes = STANDARD.decode(base64_string).unwrap();

        let mut weights = Vec::new();
        let mut biases = Vec::new();
        let mut offset = 0;
        for window in architecture.windows(2) {
            let layer_size = window[0] * window[1];
            let layer_bytes = &bytes[offset..offset + layer_size * 4];
            let layer_weights: Vec<f32> = layer_bytes
                .chunks_exact(4)
                .map(|chunk| f32::from_le_bytes(chunk.try_into().unwrap()))
                .collect();
            let layer_array =
                Array2::from_shape_vec((window[0], window[1]), layer_weights).unwrap();
            weights.push(layer_array);
            offset += layer_size * 4;

            let bias_array = if has_biases {
                let bias_size = window[1];
                let bias_bytes = &bytes[offset..offset + bias_size * 4];
                let bias_values: Vec<f32> = bias_bytes
                    .chunks_exact(4)
                    .map(|chunk| f32::from_le_bytes(chunk.try_into().unwrap()))
                    .collect();
                offset += bias_size * 4;
                Array2::from_shape_vec((1, bias_size), bias_values).unwrap()
            } else {
                Array2::<f32>::zeros((1, window[1]))
            };
            biases.push(bias_array);
        }

        Self { weights, biases }
    }
}

pub fn run_neuroevolution_training(train_args: &crate::args::TrainArgs) {
    let output = &train_args.output;
    let resume = &train_args.resume;
    let generations = train_args.generations; // TODO: Implement infinite training
    let nodisplay = train_args.nodisplay;

    // Initialize the game and neural networks for the players
    let game_config = GameConfig {
        max_skippable_track_portion: 0.1,
        ..Default::default()
    };
    // let game_fps = game_config.dt.recip();

    // Initialize the training process
    let mut training_process = if let Some(resume_path) = resume {
        println!(
            "Resuming training from log file: {}",
            resume_path.to_string_lossy()
        );
        TrainingProcess::continue_from_log(N_PLAYERS, game_config, &resume_path.to_string_lossy())
    } else {
        println!("Starting new training process.");
        TrainingProcess::new(N_PLAYERS, game_config) // TODO: Add N_PLAYERS as a parameter to the CLI
    };
    training_process.set_log_file_path(&output.to_string_lossy());

    if nodisplay {
        for _ in 0..generations {
            training_process.run_generation();
        }

        return;
    }

    // Initialize the camera for rendering
    let mut moving_camera = Camera::new(SCREEN_WIDTH, SCREEN_HEIGHT, WorldCoords::origin(), 6);

    // Initialize rendering context and tools
    let sdl_context: sdl3::Sdl = sdl3::init().unwrap();
    let video_subsystem: sdl3::VideoSubsystem = sdl_context.video().unwrap();
    let window: Window = video_subsystem
        .window("Car Racing Game", SCREEN_WIDTH, SCREEN_HEIGHT)
        .position_centered()
        .build()
        .unwrap();
    let mut canvas = window.into_canvas();

    let texture_creator = canvas.texture_creator();
    let mut texture_cache: TextureCache<HashableGraphicProps> = TextureCache::new();
    let ttf_context: ttf::Sdl3TtfContext = ttf::init().unwrap();
    let text_font: TextFont = TextFont::new(
        ttf_context
            .load_font("assets/Basic-Regular.ttf", 25.)
            .unwrap(),
        "Basic-Regular",
    );

    'running: loop {
        // let time: time::Instant = time::Instant::now();

        // Read the events
        let mut event_pump = sdl_context.event_pump().unwrap();

        for event in event_pump.poll_iter() {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } => break 'running,
                _ => (),
            }
        }

        training_process.run_training_iteration();

        let game = &mut training_process.game;

        // select the player with the highest progression
        let mut best_player_idx = 0;
        let mut best_progression = game.player_progressions()[0].last_checkpoint_idx();
        for (id, progression) in game.player_progressions().iter().enumerate() {
            if progression.last_checkpoint_idx() > best_progression {
                best_player_idx = id;
                best_progression = progression.last_checkpoint_idx();
            }
        }

        // Move to best player's car position
        moving_camera.set_coords(game.players()[best_player_idx].car().coords());

        game.render_onto(
            &moving_camera,
            &mut canvas,
            &texture_creator,
            &mut texture_cache,
            &text_font,
        );

        canvas.present();

        // let frame_duration: Duration =
        //     Duration::new(0, (1_000_000_000f32 / game_fps).round() as u32);
        // if let Some(remaining_time) = frame_duration.checked_sub(time.elapsed()) {
        //     std::thread::sleep(remaining_time);
        // }
    }
}

pub struct ConsensusNNModel {
    nns: Vec<NeuralNetwork>,
}

impl ConsensusNNModel {
    pub fn new(nns: Vec<NeuralNetwork>) -> Self {
        Self { nns }
    }

    pub fn load_from_file(path: &str) -> Self {
        // .model files contain, on each line, the ascii representation of a neural network
        let nns = std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(NeuralNetwork::from_ascii)
            .collect::<Vec<_>>();
        Self { nns }
    }

    pub fn make_decision(&self, game: &Game, player_idx: usize) -> PlayerDecision {
        // let time = time::Instant::now();
        // let mut last_dt = time.elapsed().as_micros();
        let mut output_sum = Array2::<f32>::zeros((1, NN_ARCHITECTURE.last().copied().unwrap()));
        // println!(
        //     "Created input vector in {} µs",
        //     time.elapsed().as_micros() - last_dt
        // );
        // last_dt = time.elapsed().as_micros();
        let input = &TrainingProcess::get_player_input_vector(game, player_idx);
        // println!(
        //     "Computed input vector in {} µs",
        //     time.elapsed().as_micros() - last_dt
        // );
        // last_dt = time.elapsed().as_micros();
        for nn in &self.nns {
            output_sum = output_sum + nn.forward(input);
        }
        // let tmp = time.elapsed().as_micros() - last_dt;
        // println!("Computed output sum in {} µs", tmp);
        // println!(
        //     "    Duration of processing each neural network: {} µs",
        //     tmp / (self.nns.len() as u128)
        // );
        // last_dt = time.elapsed().as_micros();
        let output_avg = output_sum / (self.nns.len() as f32);
        // println!(
        //     "Computed output average in {} µs",
        //     time.elapsed().as_micros() - last_dt
        // );
        // last_dt = time.elapsed().as_micros();
        let decision = TrainingProcess::get_player_decision_from_nn_output(
            &game.players()[player_idx],
            &output_avg,
        );
        // println!(
        //     "Computed player decision in {} µs",
        //     time.elapsed().as_micros() - last_dt
        // );
        decision
    }
}

pub fn run_model_controlled_game(model_paths: Vec<String>) {
    if VSYNC_ENABLED {
        sdl3::hint::set("SDL_RENDER_VSYNC", "1");
    }

    let game_config = GameConfig::default();
    let game_fps = game_config.dt.recip();
    let mut game = Game::init_game(model_paths.len(), game_config);

    let models = model_paths
        .iter()
        .map(|path| ConsensusNNModel::load_from_file(path))
        .collect::<Vec<_>>();

    let n_ai_models = model_paths.len();
    for (i, model_path) in model_paths.iter().enumerate() {
        game.mut_players()[i].mut_car().set_color(Color::RGB(
            0,
            255 - (i) as u8 * (255 / n_ai_models as u8),
            (i) as u8 * (255 / n_ai_models as u8),
        ));
        let mut name = model_path.clone();
        if let Some(pos) = name.rfind('/') {
            name = name[pos + 1..].to_string();
        }
        if let Some(pos) = name.rfind('\\') {
            name = name[pos + 1..].to_string();
        }
        if let Some(pos) = name.rfind(".model") {
            name = name[..pos].to_string();
        }
        game.mut_players()[i].set_name(name);
    }

    let mut moving_camera = Camera::new(
        SCREEN_WIDTH,
        SCREEN_HEIGHT,
        WorldCoords::origin(),
        (SCREEN_WIDTH as f32 / (game.players()[0].car().length.value() / 0.03)).round() as u32,
        // car length is 3% of the camera width
    );

    // Initialize rendering context and tools
    let sdl_context: sdl3::Sdl = sdl3::init().unwrap();
    let video_subsystem: sdl3::VideoSubsystem = sdl_context.video().unwrap();
    let window: Window = video_subsystem
        .window("Car Racing Game", SCREEN_WIDTH, SCREEN_HEIGHT)
        .position_centered()
        .build()
        .unwrap();
    let mut canvas = window.into_canvas();

    let texture_creator = canvas.texture_creator();
    let mut texture_cache: TextureCache<HashableGraphicProps> = TextureCache::new();
    let ttf_context: ttf::Sdl3TtfContext = ttf::init().unwrap();
    let text_font: TextFont = TextFont::new(
        ttf_context
            .load_font("assets/Basic-Regular.ttf", 25.)
            .unwrap(),
        "Basic-Regular",
    );

    let mut event_pump = sdl_context.event_pump().unwrap();

    'running: loop {
        let time: time::Instant = time::Instant::now();

        for event in event_pump.poll_iter() {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } => break 'running,
                _ => (),
            }
        }

        for (i, model) in models.iter().enumerate() {
            let player_decision = model.make_decision(&game, i);
            game.mut_players()[i].make_decision(player_decision);
        }

        game.update();

        // move camera to the best player
        let mut best_player_idx = 0;
        let mut best_progression = game.player_progressions()[0].last_checkpoint_idx();
        for (id, progression) in game.player_progressions().iter().enumerate() {
            if progression.last_checkpoint_idx() > best_progression {
                best_player_idx = id;
                best_progression = progression.last_checkpoint_idx();
            }
        }
        moving_camera.set_coords(game.players()[best_player_idx].car().coords());

        game.render_onto(
            &moving_camera,
            &mut canvas,
            &texture_creator,
            &mut texture_cache,
            &text_font,
        );

        canvas.present();

        let frame_duration: Duration =
            Duration::new(0, (1_000_000_000f32 / game_fps).round() as u32);
        if let Some(remaining_time) = frame_duration.checked_sub(time.elapsed()) {
            std::thread::sleep(remaining_time);
        }

        if game.game_tick().is_multiple_of(10) {
            println!("Ranking:");
            // sort the players by their progression
            let mut ranking = game
                .players()
                .iter()
                .zip(game.player_progressions().iter())
                .collect::<Vec<_>>();
            ranking.sort_by(|(_, a), (_, b)| {
                b.last_checkpoint_idx()
                    .partial_cmp(&a.last_checkpoint_idx())
                    .unwrap()
            });

            for (i, (player, progression)) in ranking.iter().enumerate() {
                println!(
                    "rank {}: {} with lap: {:?}, checkpoint: {:?}",
                    i + 1,
                    player.name(),
                    progression.lap_count(),
                    progression.last_checkpoint_idx()
                );
            }
        }
    }
}

pub fn get_first_intersection(
    base_point: &WorldCoords,
    direction: &WorldVector,
    polygons: &[&WorldPolygon],
) -> Option<WorldCoords> {
    // This function was generated by a Claude AI model

    const EPSILON: f32 = 1e-6;

    let direction = direction.normalized();

    let mut closest_t = f32::INFINITY;

    for polygon in polygons {
        let vertices = polygon.vertices();
        let n = vertices.len();
        if n < 2 {
            continue;
        }

        let (px, py) = (base_point.x().value(), base_point.y().value());
        let (dx, dy) = (direction.x().value(), direction.y().value());

        for i in 0..n {
            let a = vertices[i];
            let b = vertices[(i + 1) % n]; // wraps around to close the polygon

            // Edge vector e = b - a
            let (ex, ey) = (b.x().value() - a.x().value(), b.y().value() - a.y().value());

            // Solve  base + t * d = a + u * e  using 2D cross products.
            let denom = dx * ey - dy * ex; // d × e
            if denom.abs() < EPSILON {
                continue; // ray is parallel to this edge (or direction is zero)
            }

            let (wx, wy) = (a.x().value() - px, a.y().value() - py); // w = a - base
            let t = (wx * ey - wy * ex) / denom; // w × e / d × e
            let u = (wx * dy - wy * dx) / denom; // w × d / d × e

            // t >= 0: hit is in front of the ray; 0 <= u <= 1: hit lies on the edge
            if t >= 0. && (0.0..=1.0).contains(&u) && t < closest_t {
                closest_t = t;
            }
        }
    }

    if closest_t.is_finite() {
        Some(*base_point + closest_t * direction)
    } else {
        None
    }
}
