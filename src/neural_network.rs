use base64::{Engine as _, engine::general_purpose::STANDARD};
use ndarray::Array2;
use ndarray_rand::{RandomExt as _, rand_distr::StandardNormal};

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

#[derive(Clone)]
pub struct NeuralNetwork {
    weights: Vec<Array2<f32>>,
    biases: Vec<Array2<f32>>,
}

impl NeuralNetwork {
    pub fn random_normal(architecture: &[usize]) -> Self {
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

    pub fn forward(&self, input: &Array2<f32>) -> Array2<f32> {
        let mut output = input.clone();
        for (layer, bias) in self.weights.iter().zip(&self.biases) {
            output = output.dot(layer);
            output += bias; // (1, n_out) bias is broadcast over the rows
            output.mapv_inplace(sigmoid);
        }
        output
    }

    pub fn mutate(&mut self, mutation_rate: f32) {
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

    pub fn as_ascii(&self) -> String {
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

    pub fn from_ascii(ascii: &str) -> Self {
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
            let (chunks, _) = layer_bytes.as_chunks::<4>();
            let layer_weights: Vec<f32> = chunks
                .iter()
                .map(|&chunk| f32::from_le_bytes(chunk))
                .collect();
            let layer_array =
                Array2::from_shape_vec((window[0], window[1]), layer_weights).unwrap();
            weights.push(layer_array);
            offset += layer_size * 4;

            let bias_array = if has_biases {
                let bias_size = window[1];
                let bias_bytes = &bytes[offset..offset + bias_size * 4];
                let (chunks, _) = bias_bytes.as_chunks::<4>();
                let bias_values: Vec<f32> = chunks
                    .iter()
                    .map(|&chunk| f32::from_le_bytes(chunk))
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
