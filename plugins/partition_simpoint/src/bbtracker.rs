/***************************************************************************************************
* File Name:        bbtracker.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-12-10
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use core::panic;
use flate2::write::GzEncoder;
use flate2::Compression;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;

struct BbNode {
    data_rd: HashMap<u32, u32>,
    bb_ri: HashMap<u32, u32>,
    count: u32,
    bb_id: u32,
}

pub struct BbTracker {
    bb_hash: HashMap<u64, BbNode>,
    bb_id: u32,
    #[allow(dead_code)]
    file_path: PathBuf,
    gzfile: Option<GzEncoder<BufWriter<File>>>,
    total_inst: i64,
    signature: SignatureMeta,
    represent_method: RepresentMethod,
}

// create a enum group to represent different kinds of signatures
#[derive(Debug, Clone, Copy)]
pub enum SignatureMeta {
    BbvOnly,
    BbvRd,
    BbvRi,
    BbvRdRi,
}

impl SignatureMeta {
    pub fn needs_data_rd(&self) -> bool {
        matches!(self, SignatureMeta::BbvRd | SignatureMeta::BbvRdRi)
    }
    pub fn needs_bb_ri(&self) -> bool {
        matches!(self, SignatureMeta::BbvRi | SignatureMeta::BbvRdRi)
    }
}

#[derive(Debug, Clone, Copy)]
pub enum RepresentMethod {
    Median,
    LargestValue,
    Mean,
    LargestFreq,
}

impl BbTracker {
    pub fn new(
        dir_name: &str,
        out_name: &str,
        signature: SignatureMeta,
        represent_method: RepresentMethod,
    ) -> Self {
        // Create PathBuf object
        let mut path = PathBuf::from(dir_name);
        // Check if directory exists, create if not
        if !path.exists() {
            std::fs::create_dir_all(&path).unwrap_or_else(|e| {
                panic!("Cannot create directory {}: {}", path.display(), e);
            });
        }
        path.push(out_name);
        let file = File::create(&path).unwrap();
        let gzfile = GzEncoder::new(BufWriter::new(file), Compression::default());

        BbTracker {
            bb_hash: HashMap::new(),
            bb_id: 0,
            file_path: path,
            gzfile: Some(gzfile),
            total_inst: 0,
            signature,
            represent_method,
        }
    }

    fn create_bb_node(
        &mut self,
        num_inst: u32,
        data_rd_hist: Option<HashMap<u32, u32>>,
        ri: Option<u32>,
    ) -> BbNode {
        let mut node = BbNode {
            bb_id: self.bb_id,
            count: num_inst,
            data_rd: data_rd_hist.unwrap_or_else(HashMap::new),
            bb_ri: HashMap::new(),
        };
        self.bb_id += 1;
        if let Some(ri) = ri {
            node.bb_ri.insert(ri, 1);
        }
        node
    }

    fn median_from_histogram(&self, histogram: &HashMap<u32, u32>) -> u32 {
        // Collect all entries and sort them by key (the numerical value)
        let mut entries: Vec<(u32, u32)> = histogram.clone().into_iter().collect();
        entries.sort_by_key(|&(value, _)| value);

        // Calculate the total of all frequency counts
        let total_count: u32 = entries.iter().map(|&(_, count)| count).sum();

        // If the histogram is empty, then panic (alternatively, you can return another marker value)
        if total_count == 0 {
            panic!("The histogram is empty!");
        }

        // Calculate the index positions for the median (note: for an even total count, there are two middle values)
        let mid1 = (total_count - 1) / 2;
        let mid2 = total_count / 2;

        let mut cumulative_count = 0;
        let mut median_values = Vec::new();

        // Iterate over the sorted entries and record the corresponding value when the cumulative frequency exceeds the median positions
        for (value, count) in entries {
            cumulative_count += count;

            // Save the median candidate value when the cumulative count first exceeds mid1
            if cumulative_count > mid1 && median_values.is_empty() {
                median_values.push(value);
            }
            // Save the second median candidate value when the cumulative count exceeds mid2 and exit the loop
            if cumulative_count > mid2 {
                median_values.push(value);
                break;
            }
        }

        // Return the median based on the number of candidate values.
        // For an odd total, there's only one candidate; for an even total, calculate the average (integer division)
        if median_values.len() == 1 {
            median_values[0]
        } else {
            (median_values[0] + median_values[1]) / 2
        }
    }

    fn mean_from_histogram(&self, histogram: &HashMap<u32, u32>) -> u32 {
        let mut sum: u64 = 0;
        let mut count: u64 = 0;
        if histogram.is_empty() {
            return 0;
        }
        for (&value, &freq) in histogram.iter() {
            sum += value as u64 * freq as u64;
            count += freq as u64;
        }

        (sum / count) as u32
    }

    fn largest_value_from_histogram(&self, histogram: &HashMap<u32, u32>) -> u32 {
        histogram.keys().max().cloned().unwrap_or(0)
    }

    fn largest_freq_from_histogram(&self, histogram: &HashMap<u32, u32>) -> u32 {
        let largest_freq_key = histogram
            .iter()
            .max_by_key(|&(_, &count)| count)
            .map(|(&value, _)| value);
        if largest_freq_key.is_none() {
            self.largest_value_from_histogram(histogram)
        } else {
            largest_freq_key.unwrap()
        }
    }

    fn find_or_create_bb_node(
        &mut self,
        pc: u64,
        num_inst: u32,
        data_rd_hist: Option<HashMap<u32, u32>>,
        ri: Option<u32>,
    ) {
        let entry = self.bb_hash.entry(pc);
        if let std::collections::hash_map::Entry::Occupied(mut node) = entry {
            node.get_mut().count += num_inst;
            if self.signature.needs_data_rd() {
                let data_rd_hist =
                    data_rd_hist.expect("data_rd_hist is None but signature needs data_rd!");
                for (key, value) in data_rd_hist {
                    *node.get_mut().data_rd.entry(key).or_insert(0) += value;
                }
            }

            if self.signature.needs_bb_ri() {
                let ri = ri.expect("ri is None but signature needs bb_ri!");
                *node.get_mut().bb_ri.entry(ri).or_insert(0) += 1;
            }
        } else {
            let node = self.create_bb_node(num_inst, data_rd_hist, ri);
            self.bb_hash.insert(pc, node);
        }
    }

    fn print_bb_hash(&mut self) {
        // iterate the bb hash by bb_id order and collect the its BbNode into a vector
        let mut sorted_nodes: Vec<_> = self
            .bb_hash
            .iter()
            .filter(|&(_, node)| node.count > 0)
            .collect();
        // sort the vector by bb_id
        sorted_nodes.sort_by_key(|&(_, node)| node.bb_id);

        write!(self.gzfile.as_mut().unwrap(), "T").unwrap();
        for (_, node) in sorted_nodes {
            let mut formated_output = format!(":{}:{}", node.bb_id + 1, node.count);
            match self.represent_method {
                RepresentMethod::Median => {
                    if self.signature.needs_data_rd() {
                        if node.data_rd.is_empty() {
                            formated_output.push_str(":0");
                        } else {
                            let data_rd_median = self.median_from_histogram(&node.data_rd);
                            formated_output.push_str(&format!(":{}", data_rd_median));
                        }
                    }
                    if self.signature.needs_bb_ri() {
                        if node.bb_ri.is_empty() {
                            formated_output.push_str(":0");
                        } else {
                            let bb_ri_median = self.median_from_histogram(&node.bb_ri);
                            formated_output.push_str(&format!(":{}", bb_ri_median));
                        }
                    }
                }
                RepresentMethod::LargestValue => {
                    if self.signature.needs_data_rd() {
                        let data_rd_largest_value =
                            self.largest_value_from_histogram(&node.data_rd);
                        formated_output.push_str(&format!(":{}", data_rd_largest_value));
                    }
                    if self.signature.needs_bb_ri() {
                        let bb_ri_largest_value = self.largest_value_from_histogram(&node.bb_ri);
                        formated_output.push_str(&format!(":{}", bb_ri_largest_value));
                    }
                }
                RepresentMethod::Mean => {
                    if self.signature.needs_data_rd() {
                        let data_rd_mean = self.mean_from_histogram(&node.data_rd);
                        formated_output.push_str(&format!(":{}", data_rd_mean));
                    }
                    if self.signature.needs_bb_ri() {
                        let bb_ri_mean = self.mean_from_histogram(&node.bb_ri);
                        formated_output.push_str(&format!(":{}", bb_ri_mean));
                    }
                }
                RepresentMethod::LargestFreq => {
                    if self.signature.needs_data_rd() {
                        let data_rd_largest_freq = self.largest_freq_from_histogram(&node.data_rd);
                        formated_output.push_str(&format!(":{}", data_rd_largest_freq));
                    }
                    if self.signature.needs_bb_ri() {
                        let bb_ri_largest_freq = self.largest_freq_from_histogram(&node.bb_ri);
                        formated_output.push_str(&format!(":{}", bb_ri_largest_freq));
                    }
                }
            }
            // clear statistics
            formated_output.push_str("   ");
            write!(self.gzfile.as_mut().unwrap(), "{}", formated_output).unwrap();
        }

        writeln!(self.gzfile.as_mut().unwrap()).unwrap();
        self.gzfile.as_mut().unwrap().flush().unwrap();

        // clear statistics
        self.bb_hash
            .iter_mut()
            .filter(|(_, node)| node.count > 0)
            .for_each(|(_, node)| {
                node.count = 0;
                node.data_rd.clear();
                node.bb_ri.clear();
            })
    }

    pub fn bb_tracker(
        &mut self,
        pc: u64,
        num_inst: u32,
        data_rd: Option<HashMap<u32, u32>>,
        bb_ri: Option<u32>,
        end: bool,
    ) {
        if self.gzfile.is_none() {
            panic!("Gzfile is already closed!");
        }
        if num_inst > 0 && pc != 0 {
            self.find_or_create_bb_node(pc, num_inst, data_rd, bb_ri);
            self.total_inst += num_inst as i64;
        }

        if end {
            self.print_bb_hash();
        }
    }

    pub fn close(&mut self) {
        self.print_bb_hash();
        let gzfile = self.gzfile.take().unwrap();
        gzfile.finish().unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;

    // Test helper struct for automatic cleanup of test files
    struct TestBbTracker {
        bb_tracker: PathBuf,
    }

    impl Drop for TestBbTracker {
        fn drop(&mut self) {
            if std::path::Path::new(&self.bb_tracker).exists() {
                std::fs::remove_file(&self.bb_tracker).unwrap_or_default();
            }
        }
    }

    // Test median calculation for odd frequencies
    #[test]
    fn test_odd_median() {
        let mut bb_tracker = BbTracker::new(
            "./",
            "test_odd.gz",
            SignatureMeta::BbvOnly,
            RepresentMethod::Median,
        );
        let mut histogram = HashMap::new();
        histogram.insert(4, 1); // value 4 appears 1 time
        histogram.insert(5, 1); // value 5 appears 1 time
        histogram.insert(6, 1); // value 6 appears 1 time
                                // After sorting: 4, 5, 6, total frequency = 3, median should be 5
        let median = bb_tracker.median_from_histogram(&histogram);

        // Automatic cleanup of test files
        let _test_cleanup = TestBbTracker {
            bb_tracker: PathBuf::from("./test_odd.gz"),
        };
        bb_tracker.close();

        assert_eq!(median, 5);
    }

    // Test median calculation for even frequencies
    #[test]
    fn test_even_median() {
        let mut bb_tracker = BbTracker::new(
            "./",
            "test_even_median.gz",
            SignatureMeta::BbvOnly,
            RepresentMethod::Median,
        );
        let mut histogram = HashMap::new();
        histogram.insert(1, 3); // value 1 appears 3 times
        histogram.insert(2, 2); // value 2 appears 2 times
        histogram.insert(3, 5); // value 3 appears 5 times
                                // Total frequency = 10 (even)
                                // This function calculates median as (2 + 3) / 2 = 2 (integer division truncates down)
        let median = bb_tracker.median_from_histogram(&histogram);

        // Automatic cleanup of test files
        let _test_cleanup = TestBbTracker {
            bb_tracker: PathBuf::from("./test_even_median.gz"),
        };
        bb_tracker.close();

        assert_eq!(median, 2);
    }

    // Test median calculation for single value
    #[test]
    fn test_single_value() {
        let mut bb_tracker = BbTracker::new(
            "./",
            "test_single.gz",
            SignatureMeta::BbvOnly,
            RepresentMethod::Median,
        );
        let mut histogram = HashMap::new();
        histogram.insert(7, 10); // value 7 appears 10 times
        let median = bb_tracker.median_from_histogram(&histogram);

        // Automatic cleanup of test files
        let _test_cleanup = TestBbTracker {
            bb_tracker: PathBuf::from("./test_single.gz"),
        };
        bb_tracker.close();

        assert_eq!(median, 7);
    }

    // Test median calculation for multiple values with same frequency
    #[test]
    fn test_multiple_same_frequency() {
        let mut bb_tracker = BbTracker::new(
            "./",
            "test_multiple.gz",
            SignatureMeta::BbvOnly,
            RepresentMethod::Median,
        );
        let mut histogram = HashMap::new();
        histogram.insert(1, 2); // value 1 appears 2 times
        histogram.insert(3, 2); // value 3 appears 2 times
        histogram.insert(5, 2); // value 5 appears 2 times
                                // Total frequency = 6, median should be 3
        let median = bb_tracker.median_from_histogram(&histogram);

        // Automatic cleanup of test files
        let _test_cleanup = TestBbTracker {
            bb_tracker: PathBuf::from("./test_multiple.gz"),
        };
        bb_tracker.close();

        assert_eq!(median, 3);
    }

    // Test that empty histogram causes panic
    #[test]
    #[should_panic(expected = "The histogram is empty!")]
    fn test_empty_histogram() {
        let bb_tracker = BbTracker::new(
            "./",
            "test_empty.gz",
            SignatureMeta::BbvOnly,
            RepresentMethod::Median,
        );
        let histogram: HashMap<u32, u32> = HashMap::new();

        // Automatic cleanup of test files
        let _test_cleanup = TestBbTracker {
            bb_tracker: PathBuf::from("./test_empty.gz"),
        };

        bb_tracker.median_from_histogram(&histogram);
    }

    // Test calculation of different representation methods
    #[test]
    fn test_different_represent_methods() {
        // Prepare test data
        let mut histogram = HashMap::new();
        histogram.insert(1, 3);
        histogram.insert(5, 1);
        histogram.insert(10, 2);

        // Test median method
        let mut bb_tracker_median = BbTracker::new(
            "./",
            "test_different_median.gz",
            SignatureMeta::BbvOnly,
            RepresentMethod::Median,
        );
        let median = bb_tracker_median.median_from_histogram(&histogram);

        // Test mean method
        let mut bb_tracker_mean = BbTracker::new(
            "./",
            "test_different_mean.gz",
            SignatureMeta::BbvOnly,
            RepresentMethod::Mean,
        );
        let mean = bb_tracker_mean.mean_from_histogram(&histogram);

        // Test largest value method
        let mut bb_tracker_largest = BbTracker::new(
            "./",
            "test_largest.gz",
            SignatureMeta::BbvOnly,
            RepresentMethod::LargestValue,
        );
        let largest = bb_tracker_largest.largest_value_from_histogram(&histogram);

        // Test largest frequency method
        let mut bb_tracker_freq = BbTracker::new(
            "./",
            "test_freq.gz",
            SignatureMeta::BbvOnly,
            RepresentMethod::LargestFreq,
        );
        let freq = bb_tracker_freq.largest_freq_from_histogram(&histogram);

        // Automatic cleanup of test files
        let _test_cleanup1 = TestBbTracker {
            bb_tracker: PathBuf::from("./test_different_median.gz"),
        };
        let _test_cleanup2 = TestBbTracker {
            bb_tracker: PathBuf::from("./test_different_mean.gz"),
        };
        let _test_cleanup3 = TestBbTracker {
            bb_tracker: PathBuf::from("./test_largest.gz"),
        };
        let _test_cleanup4 = TestBbTracker {
            bb_tracker: PathBuf::from("./test_freq.gz"),
        };

        bb_tracker_median.close();
        bb_tracker_mean.close();
        bb_tracker_largest.close();
        bb_tracker_freq.close();

        // Verify results
        assert_eq!(median, 3); // median should be 3, [1, 1, 1, 5, 10, 10]
        assert_eq!(mean, 4); // mean should be (1*3 + 5*1 + 10*2)/6 = 4.5, truncated to 4
        assert_eq!(largest, 10); // largest value should be 10
        assert_eq!(freq, 1); // value with highest frequency is 1 (appears 3 times)
    }
}
