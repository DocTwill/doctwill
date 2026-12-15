// Optional, local macOS OCR control for the public receipt benchmark.
import Foundation
import Vision

let image = FileHandle.standardInput.readDataToEndOfFile()
let request = VNRecognizeTextRequest()
request.recognitionLevel = .accurate
request.usesLanguageCorrection = false
request.recognitionLanguages = ["en-US"]
try VNImageRequestHandler(data: image).perform([request])
let lines = (request.results ?? []).compactMap { $0.topCandidates(1).first }
let weight = lines.reduce(0) { $0 + $1.string.count }
let confidence = lines.reduce(0.0) { $0 + Double($1.confidence) * Double($1.string.count) }
let result: [String: Any] = ["text": lines.map { $0.string }.joined(separator: "\n"),
                             "confidence": confidence * 100.0 / Double(max(1, weight))]
FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: result))
