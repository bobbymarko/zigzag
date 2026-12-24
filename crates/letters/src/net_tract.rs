//! Runs StitchLetter's model with tract, where the studio has it anyway.

use crate::{Array, HEIGHT};
use anyhow::{ensure, Result};
use std::collections::BTreeMap;
use std::sync::Arc;
use tract_onnx::prelude::*;

pub(crate) struct Net {
    file: Vec<u8>,
    /// The model made ready for each width of picture there's been.
    plans: BTreeMap<usize, Arc<TypedRunnableModel>>,
}

impl Net {
    pub fn load(file: Vec<u8>) -> Result<Net> {
        let mut net = Net { file, plans: BTreeMap::new() };
        // (A file that isn't a model is found out here.)
        net.plan(192)?;
        Ok(net)
    }

    fn plan(&mut self, width: usize) -> Result<Arc<TypedRunnableModel>> {
        if let Some(p) = self.plans.get(&width) {
            return Ok(p.clone());
        }
        let model = tract_onnx::onnx()
            .model_for_read(&mut self.file.as_slice())?
            .with_input_fact(0, f32::fact([1, 1, HEIGHT, width]).into())?
            .into_optimized()?;
        ensure!(model.input_outlets()?.len() == 1, "The model needs one picture to read");
        let plan = model.into_runnable()?;
        self.plans.insert(width, plan.clone());
        Ok(plan)
    }

    pub fn run(&mut self, width: usize, pixels: &[f32]) -> Result<Vec<Array>> {
        let picture = Tensor::from_shape(&[1, 1, HEIGHT, width], pixels)?;
        let made = self.plan(width)?.run(tvec![picture.into()])?;
        made.iter()
            .map(|t| {
                let numbers = t.cast_to::<f32>()?;
                let data = numbers.try_as_plain_ram()?.as_slice::<f32>()?.to_vec();
                Ok(Array { shape: t.shape().to_vec(), data })
            })
            .collect()
    }
}
