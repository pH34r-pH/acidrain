# Offline electricity data

The utility table adapts Jay Huggins, National Laboratory of the Rockies, [U.S. Electric Utility Companies and Rates – Look-up by Zip Code (2025)](https://data.openei.org/submissions/10259), published November 5, 2026 through OEDI. The source data is licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). AcidRain combines the two files, keeps positive bundled residential rates, normalizes ZIPs and rounds averages. These are candidate utilities and historical utility averages. Local tariffs may differ.

The geography file adapts public domain [2020 Census Bureau cartographic boundary files](https://www.census.gov/geographies/mapping-files/time-series/geo/cartographic-boundary.2020.html). ZIP Code Tabulation Areas approximate postal ZIPs. Boundaries are simplified and quantized for offline point lookup.

To regenerate, install pyshp and shapely in a Python build environment. Download iou_zipcodes_2025.csv and non_iou_zipcodes_2025.csv from OEDI to one directory. Save the [Census ZCTA archive](https://www2.census.gov/geo/tiger/GENZ2020/shp/cb_2020_us_zcta520_500k.zip) there as areas.zip. Run python tools/build-rates.py with that directory as the argument from the repository root.
