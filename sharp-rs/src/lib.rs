pub mod internals;
use internals::VipsImageWrapper;

pub struct Sharp {
    path: String,
    resize_scale: Option<f64>,
    crop_region: Option<(i32, i32, i32, i32)>, // left, top, width, height
    output_suffix: String,
}

impl Sharp {
    /// Creates a new Sharp builder from a file path.
    pub fn from_path(path: &str) -> Self {
        internals::init_vips();

        Self {
            path: path.to_string(),
            resize_scale: None,
            crop_region: None,
            output_suffix: ".jpeg".to_string(), // default to jpeg
        }
    }

    /// Resizes the image by a given scale.
    pub fn resize(mut self, scale: f64) -> Self {
        self.resize_scale = Some(scale);
        self
    }

    /// Crops the image to the specified region.
    pub fn crop(mut self, left: i32, top: i32, width: i32, height: i32) -> Self {
        self.crop_region = Some((left, top, width, height));
        self
    }

    /// Sets the output format to WebP with the given quality (0-100).
    pub fn webp(mut self, quality: u8) -> Self {
        self.output_suffix = format!(".webp[Q={}]", quality);
        self
    }

    /// Sets the output format to JPEG with the given quality (0-100).
    pub fn jpeg(mut self, quality: u8) -> Self {
        self.output_suffix = format!(".jpg[Q={}]", quality);
        self
    }

    /// Sets the output format to PNG.
    pub fn png(mut self) -> Self {
        self.output_suffix = ".png".to_string();
        self
    }

    /// Executes the pipeline in a background thread using Tokio, returning the encoded bytes.
    pub async fn to_vec_async(self) -> Result<Vec<u8>, String> {
        tokio::task::spawn_blocking(move || {
            // 1. Load the image safely
            let mut image = VipsImageWrapper::from_file(&self.path)?;
            
            // 2. Process (Crop)
            if let Some((left, top, width, height)) = self.crop_region {
                image = image.crop(left, top, width, height)?;
            }

            // 3. Process (Resize)
            if let Some(scale) = self.resize_scale {
                image = image.resize(scale)?;
            }
            
            // 4. Encode to memory buffer
            let encoded_bytes = image.write_to_buffer(&self.output_suffix)?;
            
            Ok(encoded_bytes)
        })
        .await
        .map_err(|_| "Tokio task panicked".to_string())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::internals::testing::get_active_allocations;

    #[test]
    fn test_no_memory_leaks_on_load() {
        internals::init_vips();
        let initial_allocs = get_active_allocations();
        
        {
            let _image = VipsImageWrapper::from_file("Cargo.toml");
        }
        
        let final_allocs = get_active_allocations();
        assert_eq!(initial_allocs, final_allocs, "MEMORY LEAK DETECTED!");
    }
}
